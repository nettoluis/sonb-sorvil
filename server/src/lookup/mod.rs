//! `GET /v1/isbn/{isbn}`: local catalog → BrasilAPI → Open Library →
//! Google Books, with a 24 h negative cache. Providers sit behind
//! [`IsbnProvider`] so tests can mock them.

pub mod brasilapi;
pub mod googlebooks;
pub mod openlibrary;

use std::{future::Future, pin::Pin, sync::Arc, time::Duration};

use axum::{
    extract::{Path, State},
    http::StatusCode,
};
use serde_json::Value;
use sqlx::SqliteConnection;

use crate::{
    auth::AuthUser,
    db,
    error::{ApiError, ApiResult, Json},
    ids,
    isbn::{isbn13_to_isbn10, normalize_isbn},
    sync::{push, Book},
    AppState,
};

pub const USER_AGENT: &str = "Sorvil/0.1 (self-hosted reading tracker)";
pub const PROVIDER_TIMEOUT: Duration = Duration::from_secs(5);
pub const NEGATIVE_CACHE_MS: i64 = 24 * 60 * 60 * 1000;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Normalized metadata returned by a provider.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BookMeta {
    pub title: String,
    pub subtitle: Option<String>,
    pub authors: Vec<String>,
    pub publisher: Option<String>,
    pub published_year: Option<i64>,
    pub page_count: Option<i64>,
    pub language: Option<String>,
    pub cover_url: Option<String>,
    pub description: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum ProviderError {
    #[error("HTTP error: {0}")]
    Http(String),
    #[error("{0}")]
    Other(String),
}

impl From<reqwest::Error> for ProviderError {
    fn from(e: reqwest::Error) -> Self {
        ProviderError::Http(e.to_string())
    }
}

pub trait IsbnProvider: Send + Sync {
    fn name(&self) -> &'static str;
    /// `Ok(None)` = definitively not found; `Err` = could not tell.
    fn lookup<'a>(
        &'a self,
        isbn13: &'a str,
    ) -> BoxFuture<'a, Result<Option<BookMeta>, ProviderError>>;
}

/// HTTP client shared by the real providers (rustls + ring, 5 s timeout).
pub fn http_client() -> anyhow::Result<reqwest::Client> {
    // ring keeps the build light (no aws-lc C/cmake build); it lacks
    // post-quantum key exchange, which is irrelevant for fetching public
    // book metadata. Ignore the error if a provider was already installed.
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    Ok(reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .timeout(PROVIDER_TIMEOUT)
        .connect_timeout(PROVIDER_TIMEOUT)
        .build()?)
}

/// BrasilAPI → Open Library → Google Books.
pub fn default_providers() -> anyhow::Result<Vec<Arc<dyn IsbnProvider>>> {
    let client = http_client()?;
    Ok(vec![
        Arc::new(brasilapi::BrasilApi::new(client.clone())),
        Arc::new(openlibrary::OpenLibrary::new(client.clone())),
        Arc::new(googlebooks::GoogleBooks::new(client)),
    ])
}

/// GET + JSON for providers: 404 (or a status in `also_not_found`) →
/// `Ok(None)`, other non-2xx → `Err`.
pub(crate) async fn get_json(
    client: &reqwest::Client,
    url: &str,
    also_not_found: &[reqwest::StatusCode],
) -> Result<Option<Value>, ProviderError> {
    let resp = client.get(url).send().await?;
    let status = resp.status();
    if status == reqwest::StatusCode::NOT_FOUND || also_not_found.contains(&status) {
        return Ok(None);
    }
    if !status.is_success() {
        return Err(ProviderError::Http(format!("status {status}")));
    }
    Ok(Some(resp.json::<Value>().await?))
}

/// Trimmed non-empty string.
pub(crate) fn text(v: &Value) -> Option<String> {
    v.as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// Positive integer from a JSON number or a numeric string.
pub(crate) fn positive_int(v: &Value) -> Option<i64> {
    let n = match v {
        Value::Number(n) => n.as_i64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }?;
    (n > 0).then_some(n)
}

/// First standalone run of exactly four digits in free text
/// ("March 1995", "c1995", "1995-03-01" → 1995).
pub fn parse_year(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i].is_ascii_digit() {
            let start = i;
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
            }
            if i - start == 4 {
                return s[start..i].parse().ok();
            }
        } else {
            i += 1;
        }
    }
    None
}

pub(crate) fn year_of(v: &Value) -> Option<i64> {
    match v {
        Value::Number(n) => n.as_i64().filter(|y| (1000..=9999).contains(y)),
        Value::String(s) => parse_year(s),
        _ => None,
    }
}

pub(crate) fn https(url: String) -> String {
    match url.strip_prefix("http://") {
        Some(rest) => format!("https://{rest}"),
        None => url,
    }
}

// ------------------------------------------------------------- handler

async fn find_live_by_isbn(
    conn: &mut SqliteConnection,
    isbn13: &str,
) -> Result<Option<Book>, sqlx::Error> {
    sqlx::query_as("SELECT * FROM books WHERE isbn13 = ? AND deleted = 0 LIMIT 1")
        .bind(isbn13)
        .fetch_optional(conn)
        .await
}

fn not_found() -> ApiError {
    ApiError::not_found("ISBN não encontrado. Cadastre o livro manualmente.")
}

pub async fn isbn_handler(
    State(state): State<AppState>,
    user: AuthUser,
    Path(raw): Path<String>,
) -> ApiResult<Json<Book>> {
    let isbn13 = normalize_isbn(&raw)
        .ok_or_else(|| ApiError::new(StatusCode::BAD_REQUEST, "invalid_isbn", "ISBN inválido."))?;

    let mut conn = state.db.acquire().await?;
    if let Some(book) = find_live_by_isbn(&mut conn, &isbn13).await? {
        return Ok(Json(book));
    }
    let checked_at: Option<i64> =
        sqlx::query_scalar("SELECT checked_at FROM isbn_negative_cache WHERE isbn13 = ?")
            .bind(&isbn13)
            .fetch_optional(&mut *conn)
            .await?;
    if checked_at.is_some_and(|t| db::now_ms() - t < NEGATIVE_CACHE_MS) {
        return Err(not_found());
    }
    drop(conn);

    let mut any_error = false;
    let mut found = None;
    for provider in state.providers.iter() {
        match tokio::time::timeout(PROVIDER_TIMEOUT, provider.lookup(&isbn13)).await {
            Ok(Ok(Some(meta))) if !meta.title.trim().is_empty() => {
                tracing::info!(isbn13, provider = provider.name(), "ISBN found");
                found = Some(meta);
                break;
            }
            Ok(Ok(_)) => tracing::debug!(isbn13, provider = provider.name(), "ISBN not found"),
            Ok(Err(e)) => {
                any_error = true;
                tracing::warn!(isbn13, provider = provider.name(), error = %e, "ISBN provider failed");
            }
            Err(_) => {
                any_error = true;
                tracing::warn!(
                    isbn13,
                    provider = provider.name(),
                    "ISBN provider timed out"
                );
            }
        }
    }

    let Some(meta) = found else {
        // Only cache a definitive "not found" from every provider.
        if !any_error {
            sqlx::query(
                "INSERT INTO isbn_negative_cache (isbn13, checked_at) VALUES (?, ?)
                 ON CONFLICT(isbn13) DO UPDATE SET checked_at = excluded.checked_at",
            )
            .bind(&isbn13)
            .bind(db::now_ms())
            .execute(&state.db)
            .await?;
            return Err(not_found());
        }
        return Err(ApiError::not_found(
            "Não foi possível consultar o ISBN agora. Tente novamente ou cadastre manualmente.",
        ));
    };

    Ok(Json(store_found(&state, &user.id, &isbn13, meta).await?))
}

/// Inserts the found book with the derived id (or revives a tombstone with
/// that id), assigning a fresh `server_seq` so it reaches everyone by sync.
async fn store_found(
    state: &AppState,
    user_id: &str,
    isbn13: &str,
    meta: BookMeta,
) -> Result<Book, sqlx::Error> {
    let _guard = state.write_lock.lock().await;
    let mut tx = db::begin_immediate(&state.db).await?;
    // Someone may have created it while we were asking the providers.
    if let Some(book) = find_live_by_isbn(&mut tx, isbn13).await? {
        tx.commit().await?;
        return Ok(book);
    }
    let id = ids::book_id_for_isbn13(isbn13).to_string();
    let existing = push::get_book(&mut tx, &id).await?;
    let now = db::now_ms();
    let book = Book {
        id,
        modified_at: existing
            .as_ref()
            .map_or(now, |e| now.max(e.modified_at + 1)),
        deleted: false,
        isbn13: Some(isbn13.to_string()),
        isbn10: isbn13_to_isbn10(isbn13),
        title: meta.title.trim().to_string(),
        subtitle: meta.subtitle,
        authors: meta.authors,
        publisher: meta.publisher,
        published_year: meta.published_year,
        page_count: meta.page_count,
        language: meta.language,
        cover_url: meta.cover_url,
        description: meta.description,
        created_by: existing
            .as_ref()
            .map_or_else(|| user_id.to_string(), |e| e.created_by.clone()),
    };
    let seq = db::next_seq(&mut tx).await?;
    if existing.is_some() {
        push::update_book(&mut tx, &book, seq).await?;
    } else {
        push::insert_book(&mut tx, &book, seq).await?;
    }
    sqlx::query("DELETE FROM isbn_negative_cache WHERE isbn13 = ?")
        .bind(isbn13)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(book)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn year_parsing() {
        assert_eq!(parse_year("1995"), Some(1995));
        assert_eq!(parse_year("March 1995"), Some(1995));
        assert_eq!(parse_year("Mar 01, 1995"), Some(1995));
        assert_eq!(parse_year("2005-03-01"), Some(2005));
        assert_eq!(parse_year("c1987."), Some(1987));
        assert_eq!(parse_year("[19--]"), None);
        assert_eq!(parse_year("123456"), None);
        assert_eq!(parse_year(""), None);
    }

    #[test]
    fn https_upgrade() {
        assert_eq!(https("http://x/y".into()), "https://x/y");
        assert_eq!(https("https://x/y".into()), "https://x/y");
    }
}
