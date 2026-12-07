//! Opaque refresh tokens: 30-day lifetime, stored as SHA-256, rotated on
//! every use. Reusing a revoked token revokes its whole family.
//!
//! Grace window: a phone that loses the rotation response (e.g. leaving
//! Wi-Fi) retries with the token it still has. When that token was rotated
//! less than [`REFRESH_GRACE`] ago and its successor was never used, it is
//! rotated again in the same family and the unused successor is revoked
//! instead. Presenting that superseded successor later is reuse, so a thief
//! racing the client inside the window still gets the family revoked.

use std::time::Duration;

use sha2::{Digest, Sha256};
use sqlx::SqliteConnection;

use crate::{db, ids, AppState};

pub const REFRESH_TTL_MS: i64 = 30 * 24 * 60 * 60 * 1000;
/// Default grace window for presenting a just-rotated token again.
pub const REFRESH_GRACE: Duration = Duration::from_secs(60);

/// Values of `refresh_tokens.revoked_reason`.
mod reason {
    /// Exchanged for its successor (`replaced_by`).
    pub const ROTATED: &str = "rotated";
    /// Unused successor replaced by a retry within the grace window.
    pub const SUPERSEDED: &str = "superseded";
    /// Family revoked after a revoked token was presented.
    pub const REUSE: &str = "reuse";
    /// Family revoked by logout.
    pub const LOGOUT: &str = "logout";
}

pub fn generate_token() -> String {
    let mut bytes = [0u8; 32];
    rand::fill(&mut bytes);
    hex::encode(bytes)
}

pub fn hash_token(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

/// Stores a new refresh token in `family_id` and returns its plaintext.
pub async fn insert(
    conn: &mut SqliteConnection,
    user_id: &str,
    family_id: &str,
) -> Result<String, sqlx::Error> {
    Ok(insert_row(conn, user_id, family_id).await?.1)
}

/// Stores a new refresh token and returns `(row id, plaintext)`.
async fn insert_row(
    conn: &mut SqliteConnection,
    user_id: &str,
    family_id: &str,
) -> Result<(String, String), sqlx::Error> {
    let id = ids::new_v7();
    let token = generate_token();
    let now = db::now_ms();
    sqlx::query(
        "INSERT INTO refresh_tokens (id, user_id, family_id, token_hash, created_at, expires_at)
         VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(user_id)
    .bind(family_id)
    .bind(hash_token(&token))
    .bind(now)
    .bind(now + REFRESH_TTL_MS)
    .execute(conn)
    .await?;
    Ok((id, token))
}

#[derive(sqlx::FromRow)]
struct TokenRow {
    id: String,
    user_id: String,
    family_id: String,
    expires_at: i64,
    revoked_at: Option<i64>,
    revoked_reason: Option<String>,
    replaced_by: Option<String>,
}

/// Rotates `presented`. Returns `(user_id, new_token)` or `None` if the
/// token is unknown, expired or revoked (revoked ⇒ family revoked, unless it
/// is a retry within the grace window).
pub async fn rotate(
    state: &AppState,
    presented: &str,
) -> Result<Option<(String, String)>, sqlx::Error> {
    let _guard = state.write_lock.lock().await;
    let mut tx = db::begin_immediate(&state.db).await?;
    let row: Option<TokenRow> = sqlx::query_as(
        "SELECT id, user_id, family_id, expires_at, revoked_at, revoked_reason, replaced_by
         FROM refresh_tokens WHERE token_hash = ?",
    )
    .bind(hash_token(presented))
    .fetch_optional(&mut *tx)
    .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    let now = db::now_ms();
    if row.revoked_at.is_some() {
        if let Some(token) = retry_rotation(&mut tx, &row, now, state.refresh_grace_ms).await? {
            tx.commit().await?;
            tracing::info!(family = %row.family_id, "refresh retried within the grace window");
            return Ok(Some((row.user_id, token)));
        }
        revoke_family(&mut tx, &row.family_id, now, reason::REUSE).await?;
        tx.commit().await?;
        tracing::warn!(family = %row.family_id, "refresh token reuse detected; family revoked");
        return Ok(None);
    }
    if row.expires_at <= now {
        return Ok(None);
    }
    let (successor, token) = insert_row(&mut tx, &row.user_id, &row.family_id).await?;
    sqlx::query(
        "UPDATE refresh_tokens SET revoked_at = ?, revoked_reason = ?, replaced_by = ? WHERE id = ?",
    )
    .bind(now)
    .bind(reason::ROTATED)
    .bind(&successor)
    .bind(&row.id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Some((row.user_id, token)))
}

/// The grace-window case of presenting a revoked token: `row` was rotated
/// less than `grace_ms` ago and its successor is still unused. Revokes that
/// successor and issues a new token in the same family. `None` (nothing
/// changed) in every other case. The window counts from the original
/// rotation, so retries do not extend it.
async fn retry_rotation(
    conn: &mut SqliteConnection,
    row: &TokenRow,
    now: i64,
    grace_ms: i64,
) -> Result<Option<String>, sqlx::Error> {
    let recently_rotated = row.revoked_reason.as_deref() == Some(reason::ROTATED)
        && row
            .revoked_at
            .is_some_and(|at| now < at.saturating_add(grace_ms));
    let Some(successor) = row.replaced_by.as_deref().filter(|_| recently_rotated) else {
        return Ok(None);
    };
    // Unused = never rotated, nor revoked by logout or reuse detection.
    let superseded = sqlx::query(
        "UPDATE refresh_tokens SET revoked_at = ?, revoked_reason = ?
         WHERE id = ? AND family_id = ? AND revoked_at IS NULL AND expires_at > ?",
    )
    .bind(now)
    .bind(reason::SUPERSEDED)
    .bind(successor)
    .bind(&row.family_id)
    .bind(now)
    .execute(&mut *conn)
    .await?
    .rows_affected()
        == 1;
    if !superseded {
        return Ok(None);
    }
    let (new_id, token) = insert_row(&mut *conn, &row.user_id, &row.family_id).await?;
    sqlx::query("UPDATE refresh_tokens SET replaced_by = ? WHERE id = ?")
        .bind(&new_id)
        .bind(&row.id)
        .execute(&mut *conn)
        .await?;
    Ok(Some(token))
}

async fn revoke_family(
    conn: &mut SqliteConnection,
    family_id: &str,
    now: i64,
    why: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE refresh_tokens SET revoked_at = ?, revoked_reason = ?
         WHERE family_id = ? AND revoked_at IS NULL",
    )
    .bind(now)
    .bind(why)
    .bind(family_id)
    .execute(conn)
    .await?;
    Ok(())
}

/// Logout: revokes the family of `presented` (no-op if unknown).
pub async fn revoke_by_token(state: &AppState, presented: &str) -> Result<(), sqlx::Error> {
    let _guard = state.write_lock.lock().await;
    let mut tx = db::begin_immediate(&state.db).await?;
    let family: Option<String> =
        sqlx::query_scalar("SELECT family_id FROM refresh_tokens WHERE token_hash = ?")
            .bind(hash_token(presented))
            .fetch_optional(&mut *tx)
            .await?;
    if let Some(family) = family {
        revoke_family(&mut tx, &family, db::now_ms(), reason::LOGOUT).await?;
    }
    tx.commit().await?;
    Ok(())
}
