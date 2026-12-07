//! Push validations, in the order of docs/api.md:
//! 1. user-scoped rows belong to the token's user (`forbidden`);
//! 2. `book_id` exists (`missing_book`);
//! 3. `isbn13`, when present, is a valid normalized ISBN-13 (`invalid_isbn`);
//! 4. no other live book has that `isbn13` (`isbn_exists` + `canonical_id`);
//! 5. a new book with `isbn13` uses the derived id (`bad_id`, insert only);
//! 6. only the stored `created_by` may delete a book; a new book must be
//!    created by the token's user (`forbidden`).
//!
//! Checks 4 and 5 apply to live rows only: a tombstone never creates a
//! duplicate catalog entry, and rejecting it would keep the client's
//! `isbn_exists` cleanup (which deletes the duplicate) from converging.

use sqlx::SqliteConnection;

use super::Book;
use crate::{ids, isbn::is_valid_isbn13};

pub const FORBIDDEN: &str = "forbidden";
pub const MISSING_BOOK: &str = "missing_book";
pub const INVALID_ISBN: &str = "invalid_isbn";
pub const ISBN_EXISTS: &str = "isbn_exists";
pub const BAD_ID: &str = "bad_id";

#[derive(Debug, Clone, PartialEq)]
pub struct Rejection {
    pub reason: &'static str,
    pub canonical_id: Option<String>,
}

impl Rejection {
    pub fn new(reason: &'static str) -> Self {
        Self {
            reason,
            canonical_id: None,
        }
    }
}

/// Check 1 for user-scoped tables: an existing row owned by someone else.
pub fn owner(stored_owner: Option<&str>, user_id: &str) -> Option<Rejection> {
    match stored_owner {
        Some(owner) if !ids::same_uuid(owner, user_id) => Some(Rejection::new(FORBIDDEN)),
        _ => None,
    }
}

/// Check 2: the referenced book exists (tombstones count as existing).
pub async fn book_exists(
    conn: &mut SqliteConnection,
    book_id: &str,
) -> Result<Option<Rejection>, sqlx::Error> {
    let found: Option<i64> = sqlx::query_scalar("SELECT 1 FROM books WHERE id = ?")
        .bind(book_id)
        .fetch_optional(conn)
        .await?;
    Ok(found.is_none().then(|| Rejection::new(MISSING_BOOK)))
}

/// Checks 3–6 for a book that would win LWW.
pub async fn book(
    conn: &mut SqliteConnection,
    user_id: &str,
    row: &Book,
    stored: Option<&Book>,
) -> Result<Option<Rejection>, sqlx::Error> {
    if let Some(isbn13) = &row.isbn13 {
        if !is_valid_isbn13(isbn13) {
            return Ok(Some(Rejection::new(INVALID_ISBN)));
        }
        if !row.deleted {
            let other: Option<String> = sqlx::query_scalar(
                "SELECT id FROM books WHERE isbn13 = ? AND deleted = 0 AND id <> ? LIMIT 1",
            )
            .bind(isbn13)
            .bind(&row.id)
            .fetch_optional(&mut *conn)
            .await?;
            if let Some(canonical) = other {
                return Ok(Some(Rejection {
                    reason: ISBN_EXISTS,
                    canonical_id: Some(canonical),
                }));
            }
            let derived = ids::book_id_for_isbn13(isbn13).to_string();
            if stored.is_none() && !ids::same_uuid(&row.id, &derived) {
                return Ok(Some(Rejection::new(BAD_ID)));
            }
        }
    }
    let allowed = match stored {
        None => ids::same_uuid(&row.created_by, user_id),
        Some(s) => !row.deleted || ids::same_uuid(&s.created_by, user_id),
    };
    Ok((!allowed).then(|| Rejection::new(FORBIDDEN)))
}
