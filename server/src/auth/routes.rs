//! `/v1/auth/*` and `/v1/me` handlers.

use axum::{extract::State, http::StatusCode, response::IntoResponse};
use serde::{Deserialize, Serialize};

use super::{jwt::ACCESS_TTL_SECS, password, refresh, AuthUser, ClientIp};
use crate::{
    db,
    error::{ApiError, ApiResult, Json},
    ids, AppState,
};

const MIN_PASSWORD_CHARS: usize = 8;
const MAX_PASSWORD_BYTES: usize = 1024;
const MAX_DISPLAY_NAME_CHARS: usize = 100;

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct User {
    pub id: String,
    pub email: String,
    pub display_name: String,
}

#[derive(Debug, Serialize)]
pub struct AuthResponse {
    pub user: User,
    pub access_token: String,
    pub refresh_token: String,
    pub expires_in: i64,
}

#[derive(Deserialize)]
pub struct RegisterRequest {
    email: String,
    password: String,
    display_name: String,
    #[serde(default)]
    invite_code: Option<String>,
}

#[derive(Deserialize)]
pub struct LoginRequest {
    email: String,
    password: String,
}

#[derive(Deserialize)]
pub struct RefreshRequest {
    refresh_token: String,
}

fn normalize_email(email: &str) -> String {
    email.trim().to_lowercase()
}

fn invalid_credentials() -> ApiError {
    ApiError::new(
        StatusCode::UNAUTHORIZED,
        "invalid_credentials",
        "E-mail ou senha incorretos.",
    )
}

async fn find_user(state: &AppState, user_id: &str) -> ApiResult<User> {
    sqlx::query_as("SELECT id, email, display_name FROM users WHERE id = ?")
        .bind(user_id)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(ApiError::invalid_refresh_token)
}

fn auth_response(state: &AppState, user: User, refresh_token: String) -> ApiResult<AuthResponse> {
    let access_token = state.jwt.issue_access(&user.id)?;
    Ok(AuthResponse {
        user,
        access_token,
        refresh_token,
        expires_in: ACCESS_TTL_SECS,
    })
}

/// New login session: a fresh refresh-token family.
async fn new_session(state: &AppState, user: User) -> ApiResult<AuthResponse> {
    let mut conn = state.db.acquire().await?;
    let token = refresh::insert(&mut conn, &user.id, &ids::new_v7()).await?;
    auth_response(state, user, token)
}

pub async fn register(
    State(state): State<AppState>,
    Json(req): Json<RegisterRequest>,
) -> ApiResult<impl IntoResponse> {
    let email = normalize_email(&req.email);
    let display_name = req.display_name.trim().to_string();
    let valid_email = email.len() <= 254
        && email
            .split_once('@')
            .is_some_and(|(local, domain)| !local.is_empty() && !domain.is_empty())
        && !email.chars().any(char::is_whitespace);
    if !valid_email {
        return Err(ApiError::bad_request("invalid_email", "E-mail inválido."));
    }
    if req.password.chars().count() < MIN_PASSWORD_CHARS {
        return Err(ApiError::bad_request(
            "weak_password",
            "A senha precisa ter pelo menos 8 caracteres.",
        ));
    }
    if req.password.len() > MAX_PASSWORD_BYTES {
        return Err(ApiError::bad_request(
            "weak_password",
            "Senha longa demais.",
        ));
    }
    if display_name.is_empty() || display_name.chars().count() > MAX_DISPLAY_NAME_CHARS {
        return Err(ApiError::bad_request(
            "invalid_display_name",
            "Informe um nome de exibição (até 100 caracteres).",
        ));
    }
    if let Some(code) = &state.registration_code {
        if req.invite_code.as_deref().map(str::trim) != Some(&**code) {
            return Err(ApiError::new(
                StatusCode::FORBIDDEN,
                "invalid_invite",
                "Código de convite inválido.",
            ));
        }
    }

    let email_taken = || {
        ApiError::new(
            StatusCode::CONFLICT,
            "email_taken",
            "Já existe uma conta com este e-mail.",
        )
    };
    let exists: Option<i64> = sqlx::query_scalar("SELECT 1 FROM users WHERE email = ?")
        .bind(&email)
        .fetch_optional(&state.db)
        .await?;
    if exists.is_some() {
        return Err(email_taken());
    }

    let hash = password::hash_password(state.passwords.clone(), req.password).await?;
    let user = User {
        id: ids::new_v7(),
        email,
        display_name,
    };
    let inserted = sqlx::query(
        "INSERT INTO users (id, email, display_name, password_hash, created_at) VALUES (?, ?, ?, ?, ?)",
    )
    .bind(&user.id)
    .bind(&user.email)
    .bind(&user.display_name)
    .bind(&hash)
    .bind(db::now_ms())
    .execute(&state.db)
    .await;
    match inserted {
        Ok(_) => {}
        Err(sqlx::Error::Database(e)) if e.is_unique_violation() => return Err(email_taken()),
        Err(e) => return Err(e.into()),
    }
    tracing::info!(user_id = %user.id, "user registered");

    let resp = new_session(&state, user).await?;
    Ok((StatusCode::CREATED, Json(resp)))
}

#[derive(sqlx::FromRow)]
struct UserWithHash {
    id: String,
    email: String,
    display_name: String,
    password_hash: String,
}

pub async fn login(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Json(req): Json<LoginRequest>,
) -> ApiResult<Json<AuthResponse>> {
    let email = normalize_email(&req.email);
    if !state.login_limiter.check(ip, &email) {
        return Err(ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "rate_limited",
            "Muitas tentativas de login. Aguarde um minuto e tente novamente.",
        ));
    }
    if req.password.len() > MAX_PASSWORD_BYTES {
        return Err(invalid_credentials());
    }
    let row: Option<UserWithHash> =
        sqlx::query_as("SELECT id, email, display_name, password_hash FROM users WHERE email = ?")
            .bind(&email)
            .fetch_optional(&state.db)
            .await?;
    let ok = password::verify_password(
        state.passwords.clone(),
        req.password,
        row.as_ref().map(|r| r.password_hash.clone()),
    )
    .await?;
    let Some(row) = row.filter(|_| ok) else {
        return Err(invalid_credentials());
    };
    let user = User {
        id: row.id,
        email: row.email,
        display_name: row.display_name,
    };
    Ok(Json(new_session(&state, user).await?))
}

pub async fn refresh(
    State(state): State<AppState>,
    Json(req): Json<RefreshRequest>,
) -> ApiResult<Json<AuthResponse>> {
    let (user_id, token) = refresh::rotate(&state, &req.refresh_token)
        .await?
        .ok_or_else(ApiError::invalid_refresh_token)?;
    let user = find_user(&state, &user_id).await?;
    Ok(Json(auth_response(&state, user, token)?))
}

pub async fn logout(
    State(state): State<AppState>,
    Json(req): Json<RefreshRequest>,
) -> ApiResult<StatusCode> {
    refresh::revoke_by_token(&state, &req.refresh_token).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn me(State(state): State<AppState>, user: AuthUser) -> ApiResult<Json<User>> {
    let user = sqlx::query_as("SELECT id, email, display_name FROM users WHERE id = ?")
        .bind(&user.id)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(ApiError::unauthorized)?;
    Ok(Json(user))
}
