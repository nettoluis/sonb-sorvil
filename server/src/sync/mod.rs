//! `POST /v1/sync`: push (LWW + validations) and pull (cursor pagination),
//! both inside a single `BEGIN IMMEDIATE` transaction.

pub mod pull;
pub mod push;
pub mod validate;

use axum::{extract::State, http::StatusCode};
use serde::{Deserialize, Deserializer, Serialize};
use sqlx::{sqlite::SqliteRow, FromRow, Row};

use crate::{
    auth::AuthUser,
    db,
    error::{ApiError, ApiResult, Json},
    AppState,
};

/// Maximum rows pushed in one request (all tables together).
pub const MAX_PUSH_ROWS: usize = 500;
/// Maximum rows returned by one pull page.
pub const PAGE_SIZE: usize = 500;

/// Deserializes `null` as the type's default (lenient for non-optional
/// fields such as `authors`).
fn null_as_default<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

fn default_daily_goal() -> i64 {
    20
}

/// Shared catalog entry. Wire format == stored columns (minus `server_seq`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, FromRow)]
pub struct Book {
    pub id: String,
    pub modified_at: i64,
    #[serde(default, deserialize_with = "null_as_default")]
    pub deleted: bool,
    #[serde(default)]
    pub isbn13: Option<String>,
    #[serde(default)]
    pub isbn10: Option<String>,
    pub title: String,
    #[serde(default)]
    pub subtitle: Option<String>,
    #[serde(default, deserialize_with = "null_as_default")]
    #[sqlx(json)]
    pub authors: Vec<String>,
    #[serde(default)]
    pub publisher: Option<String>,
    #[serde(default)]
    pub published_year: Option<i64>,
    #[serde(default)]
    pub page_count: Option<i64>,
    #[serde(default)]
    pub language: Option<String>,
    #[serde(default)]
    pub cover_url: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    pub created_by: String,
}

/// A user's shelf entry. `user_id` is server-side only (from the token).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, FromRow)]
pub struct UserBook {
    pub id: String,
    pub modified_at: i64,
    #[serde(default, deserialize_with = "null_as_default")]
    pub deleted: bool,
    pub book_id: String,
    pub status: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub current_page: i64,
    #[serde(default)]
    pub started_on: Option<String>,
    #[serde(default)]
    pub finished_on: Option<String>,
    #[serde(default)]
    pub rating: Option<i64>,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub ebook_hash: Option<String>,
    #[serde(default)]
    pub reader_locator: Option<String>,
    #[serde(default)]
    pub reader_progress: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, FromRow)]
pub struct ReadingSession {
    pub id: String,
    pub modified_at: i64,
    #[serde(default, deserialize_with = "null_as_default")]
    pub deleted: bool,
    pub book_id: String,
    pub date: String,
    pub pages: i64,
    #[serde(default)]
    pub start_page: Option<i64>,
    #[serde(default)]
    pub end_page: Option<i64>,
    #[serde(default)]
    pub duration_sec: Option<i64>,
    pub source: String,
    pub created_at: i64,
}

/// Per-user settings; `id` must equal the user id.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, FromRow)]
pub struct UserSettings {
    pub id: String,
    pub modified_at: i64,
    #[serde(default, deserialize_with = "null_as_default")]
    pub deleted: bool,
    #[serde(default = "default_daily_goal")]
    pub daily_goal_pages: i64,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct Changes {
    #[serde(default, deserialize_with = "null_as_default")]
    pub books: Vec<Book>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub user_books: Vec<UserBook>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub reading_sessions: Vec<ReadingSession>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub user_settings: Vec<UserSettings>,
}

impl Changes {
    pub fn len(&self) -> usize {
        self.books.len()
            + self.user_books.len()
            + self.reading_sessions.len()
            + self.user_settings.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[derive(Debug, Deserialize)]
pub struct SyncRequest {
    #[serde(default, deserialize_with = "null_as_default")]
    pub cursor: i64,
    #[serde(default, deserialize_with = "null_as_default")]
    pub changes: Changes,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Conflict {
    pub table: &'static str,
    pub id: String,
    pub reason: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub canonical_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server_row: Option<serde_json::Value>,
}

#[derive(Debug, Serialize)]
pub struct SyncResponse {
    pub cursor: i64,
    pub has_more: bool,
    pub server_time: i64,
    pub changes: Changes,
    pub conflicts: Vec<Conflict>,
}

/// A row plus its `server_seq` (read from the same result row).
pub struct WithSeq<T> {
    pub seq: i64,
    pub row: T,
}

impl<'r, T: FromRow<'r, SqliteRow>> FromRow<'r, SqliteRow> for WithSeq<T> {
    fn from_row(row: &'r SqliteRow) -> Result<Self, sqlx::Error> {
        Ok(Self {
            seq: row.try_get("server_seq")?,
            row: T::from_row(row)?,
        })
    }
}

pub async fn sync_handler(
    State(state): State<AppState>,
    user: AuthUser,
    Json(req): Json<SyncRequest>,
) -> ApiResult<Json<SyncResponse>> {
    if req.changes.len() > MAX_PUSH_ROWS {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "too_many_rows",
            format!("No máximo {MAX_PUSH_ROWS} linhas por sincronização; divida em lotes."),
        ));
    }

    let _guard = state.write_lock.lock().await;
    let mut tx = db::begin_immediate(&state.db).await?;
    let conflicts = push::apply(&mut tx, &user.id, req.changes).await?;
    let page = pull::pull(&mut tx, &user.id, req.cursor).await?;
    tx.commit().await?;

    if !conflicts.is_empty() {
        tracing::info!(user_id = %user.id, conflicts = conflicts.len(), "sync conflicts");
    }
    Ok(Json(SyncResponse {
        cursor: page.cursor,
        has_more: page.has_more,
        server_time: db::now_ms(),
        changes: page.changes,
        conflicts,
    }))
}
