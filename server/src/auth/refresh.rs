//! Opaque refresh tokens: 30-day lifetime, stored as SHA-256, rotated on
//! every use. Reusing a revoked token revokes its whole family.

use sha2::{Digest, Sha256};
use sqlx::SqliteConnection;

use crate::{db, ids, AppState};

pub const REFRESH_TTL_MS: i64 = 30 * 24 * 60 * 60 * 1000;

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
    let token = generate_token();
    let now = db::now_ms();
    sqlx::query(
        "INSERT INTO refresh_tokens (id, user_id, family_id, token_hash, created_at, expires_at)
         VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(ids::new_v7())
    .bind(user_id)
    .bind(family_id)
    .bind(hash_token(&token))
    .bind(now)
    .bind(now + REFRESH_TTL_MS)
    .execute(conn)
    .await?;
    Ok(token)
}

#[derive(sqlx::FromRow)]
struct TokenRow {
    id: String,
    user_id: String,
    family_id: String,
    expires_at: i64,
    revoked_at: Option<i64>,
}

/// Rotates `presented`. Returns `(user_id, new_token)` or `None` if the
/// token is unknown, expired or revoked (revoked ⇒ family revoked).
pub async fn rotate(
    state: &AppState,
    presented: &str,
) -> Result<Option<(String, String)>, sqlx::Error> {
    let _guard = state.write_lock.lock().await;
    let mut tx = db::begin_immediate(&state.db).await?;
    let row: Option<TokenRow> = sqlx::query_as(
        "SELECT id, user_id, family_id, expires_at, revoked_at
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
        revoke_family(&mut tx, &row.family_id, now).await?;
        tx.commit().await?;
        tracing::warn!(family = %row.family_id, "refresh token reuse detected; family revoked");
        return Ok(None);
    }
    if row.expires_at <= now {
        return Ok(None);
    }
    sqlx::query("UPDATE refresh_tokens SET revoked_at = ? WHERE id = ?")
        .bind(now)
        .bind(&row.id)
        .execute(&mut *tx)
        .await?;
    let token = insert(&mut tx, &row.user_id, &row.family_id).await?;
    tx.commit().await?;
    Ok(Some((row.user_id, token)))
}

async fn revoke_family(
    conn: &mut SqliteConnection,
    family_id: &str,
    now: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE refresh_tokens SET revoked_at = ? WHERE family_id = ? AND revoked_at IS NULL")
        .bind(now)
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
        revoke_family(&mut tx, &family, db::now_ms()).await?;
    }
    tx.commit().await?;
    Ok(())
}
