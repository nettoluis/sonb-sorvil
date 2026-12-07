//! Sorvil sync/auth/catalog server. The contract lives in `docs/api.md`.

pub mod auth;
pub mod config;
pub mod db;
pub mod error;
pub mod ids;
pub mod isbn;
pub mod lookup;
pub mod sync;

use std::{path::PathBuf, sync::Arc, time::Duration};

use anyhow::{Context, Result};
use axum::{
    extract::DefaultBodyLimit,
    middleware,
    routing::{get, post},
    Router,
};
use serde_json::{json, Value};
use sqlx::SqlitePool;
use tower_http::{
    compression::CompressionLayer,
    limit::RequestBodyLimitLayer,
    timeout::TimeoutLayer,
    trace::{DefaultMakeSpan, DefaultOnResponse, TraceLayer},
};
use tracing::Level;

use crate::{
    auth::{jwt::JwtKeys, password::PasswordHasherCfg, ratelimit::LoginRateLimiter},
    config::Config,
    lookup::IsbnProvider,
};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Maximum request body size.
pub const BODY_LIMIT_BYTES: usize = 5 * 1024 * 1024;
/// Whole-request timeout (the ISBN lookup alone may take 3 × 5 s).
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Clone)]
pub struct AppState {
    pub db: SqlitePool,
    pub jwt: Arc<JwtKeys>,
    pub passwords: Arc<PasswordHasherCfg>,
    pub login_limiter: Arc<LoginRateLimiter>,
    pub registration_code: Option<Arc<str>>,
    /// Serializes write transactions in-process (on top of `BEGIN IMMEDIATE`).
    pub write_lock: Arc<tokio::sync::Mutex<()>>,
    /// Refresh-token grace window in milliseconds (see `auth::refresh`).
    pub refresh_grace_ms: i64,
    pub providers: Arc<Vec<Arc<dyn IsbnProvider>>>,
}

/// Opens the database (running migrations), loads or creates the JWT secret
/// and assembles the shared state.
pub async fn build_state(
    config: &Config,
    providers: Vec<Arc<dyn IsbnProvider>>,
) -> Result<AppState> {
    let (db, db_path) = db::connect(&config.database_url).await?;

    let secret = match &config.jwt_secret {
        Some(s) => s.clone(),
        None => {
            let dir = config
                .data_dir
                .clone()
                .or_else(|| db_path.as_ref().and_then(|p| p.parent().map(PathBuf::from)))
                .unwrap_or_else(|| PathBuf::from("data"));
            auth::jwt::load_or_create_secret(&dir.join("jwt_secret"))?
        }
    };

    let passwords = PasswordHasherCfg::new(config.argon2).context("invalid argon2 params")?;

    Ok(AppState {
        db,
        jwt: Arc::new(JwtKeys::new(secret.as_bytes())?),
        passwords: Arc::new(passwords),
        login_limiter: Arc::new(LoginRateLimiter::default()),
        registration_code: config.registration_code.as_deref().map(Arc::from),
        write_lock: Arc::new(tokio::sync::Mutex::new(())),
        refresh_grace_ms: i64::try_from(config.refresh_grace.as_millis()).unwrap_or(i64::MAX),
        providers: Arc::new(providers),
    })
}

async fn health() -> axum::Json<Value> {
    axum::Json(json!({ "ok": true, "version": VERSION }))
}

/// The HTTP application.
pub fn app(state: AppState) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/v1/auth/register", post(auth::routes::register))
        .route("/v1/auth/login", post(auth::routes::login))
        .route("/v1/auth/refresh", post(auth::routes::refresh))
        .route("/v1/auth/logout", post(auth::routes::logout))
        .route("/v1/me", get(auth::routes::me))
        .route("/v1/sync", post(sync::sync_handler))
        .route("/v1/isbn/{isbn}", get(lookup::isbn_handler))
        .with_state(state)
        // Layers listed inner → outer.
        .layer(DefaultBodyLimit::disable())
        .layer(RequestBodyLimitLayer::new(BODY_LIMIT_BYTES))
        .layer(TimeoutLayer::with_status_code(
            axum::http::StatusCode::REQUEST_TIMEOUT,
            REQUEST_TIMEOUT,
        ))
        .layer(middleware::map_response(error::normalize_layer_errors))
        .layer(CompressionLayer::new())
        .layer(
            TraceLayer::new_for_http()
                .make_span_with(DefaultMakeSpan::new().level(Level::INFO))
                .on_response(DefaultOnResponse::new().level(Level::INFO)),
        )
}
