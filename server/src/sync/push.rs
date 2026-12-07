//! Push: applies incoming rows (books → user_books → reading_sessions →
//! user_settings) with last-writer-wins on `modified_at`. Must run inside
//! the sync's `BEGIN IMMEDIATE` transaction.

use sqlx::SqliteConnection;

use super::{
    validate::{self, Rejection},
    Book, Changes, Conflict, ReadingSession, UserBook, UserSettings,
};
use crate::db::next_seq;

/// Incoming wins iff strictly newer; on a tie the stored row stays.
fn incoming_wins(incoming: i64, stored: Option<i64>) -> bool {
    stored.is_none_or(|s| incoming > s)
}

fn conflict<T: serde::Serialize>(
    table: &'static str,
    id: String,
    rejection: Rejection,
    stored: Option<&T>,
) -> Conflict {
    Conflict {
        table,
        id,
        reason: rejection.reason,
        canonical_id: rejection.canonical_id,
        server_row: stored.and_then(|s| serde_json::to_value(s).ok()),
    }
}

pub async fn apply(
    conn: &mut SqliteConnection,
    user_id: &str,
    changes: Changes,
) -> Result<Vec<Conflict>, sqlx::Error> {
    let mut conflicts = Vec::new();
    for row in changes.books {
        push_book(conn, user_id, row, &mut conflicts).await?;
    }
    for row in changes.user_books {
        push_user_book(conn, user_id, row, &mut conflicts).await?;
    }
    for row in changes.reading_sessions {
        push_session(conn, user_id, row, &mut conflicts).await?;
    }
    for row in changes.user_settings {
        push_settings(conn, user_id, row, &mut conflicts).await?;
    }
    Ok(conflicts)
}

// ---------------------------------------------------------------- books

pub async fn get_book(conn: &mut SqliteConnection, id: &str) -> Result<Option<Book>, sqlx::Error> {
    sqlx::query_as("SELECT * FROM books WHERE id = ?")
        .bind(id)
        .fetch_optional(conn)
        .await
}

pub async fn insert_book(
    conn: &mut SqliteConnection,
    b: &Book,
    seq: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO books (id, isbn13, isbn10, title, subtitle, authors, publisher, published_year,
                            page_count, language, cover_url, description, created_by, modified_at,
                            deleted, server_seq)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&b.id)
    .bind(&b.isbn13)
    .bind(&b.isbn10)
    .bind(&b.title)
    .bind(&b.subtitle)
    .bind(serde_json::to_string(&b.authors).unwrap_or_else(|_| "[]".into()))
    .bind(&b.publisher)
    .bind(b.published_year)
    .bind(b.page_count)
    .bind(&b.language)
    .bind(&b.cover_url)
    .bind(&b.description)
    .bind(&b.created_by)
    .bind(b.modified_at)
    .bind(b.deleted)
    .bind(seq)
    .execute(conn)
    .await?;
    Ok(())
}

/// Updates every field except `created_by`, which keeps its stored value.
pub async fn update_book(
    conn: &mut SqliteConnection,
    b: &Book,
    seq: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE books SET isbn13 = ?, isbn10 = ?, title = ?, subtitle = ?, authors = ?, publisher = ?,
                          published_year = ?, page_count = ?, language = ?, cover_url = ?,
                          description = ?, modified_at = ?, deleted = ?, server_seq = ?
         WHERE id = ?",
    )
    .bind(&b.isbn13)
    .bind(&b.isbn10)
    .bind(&b.title)
    .bind(&b.subtitle)
    .bind(serde_json::to_string(&b.authors).unwrap_or_else(|_| "[]".into()))
    .bind(&b.publisher)
    .bind(b.published_year)
    .bind(b.page_count)
    .bind(&b.language)
    .bind(&b.cover_url)
    .bind(&b.description)
    .bind(b.modified_at)
    .bind(b.deleted)
    .bind(seq)
    .bind(&b.id)
    .execute(conn)
    .await?;
    Ok(())
}

async fn push_book(
    conn: &mut SqliteConnection,
    user_id: &str,
    row: Book,
    conflicts: &mut Vec<Conflict>,
) -> Result<(), sqlx::Error> {
    let stored = get_book(conn, &row.id).await?;
    if !incoming_wins(row.modified_at, stored.as_ref().map(|s| s.modified_at)) {
        return Ok(());
    }
    if let Some(rej) = validate::book(conn, user_id, &row, stored.as_ref()).await? {
        conflicts.push(conflict("books", row.id, rej, stored.as_ref()));
        return Ok(());
    }
    let seq = next_seq(conn).await?;
    match stored {
        None => insert_book(conn, &row, seq).await,
        Some(_) => update_book(conn, &row, seq).await,
    }
}

// ----------------------------------------------------------- user_books

async fn owner_of(
    conn: &mut SqliteConnection,
    table: &'static str,
    id: &str,
) -> Result<Option<String>, sqlx::Error> {
    let sql = match table {
        "user_books" => "SELECT user_id FROM user_books WHERE id = ?",
        "reading_sessions" => "SELECT user_id FROM reading_sessions WHERE id = ?",
        _ => "SELECT user_id FROM user_settings WHERE id = ?",
    };
    sqlx::query_scalar(sql).bind(id).fetch_optional(conn).await
}

async fn push_user_book(
    conn: &mut SqliteConnection,
    user_id: &str,
    row: UserBook,
    conflicts: &mut Vec<Conflict>,
) -> Result<(), sqlx::Error> {
    let owner = owner_of(conn, "user_books", &row.id).await?;
    if let Some(rej) = validate::owner(owner.as_deref(), user_id) {
        conflicts.push(conflict::<UserBook>("user_books", row.id, rej, None));
        return Ok(());
    }
    let stored: Option<UserBook> = sqlx::query_as("SELECT * FROM user_books WHERE id = ?")
        .bind(&row.id)
        .fetch_optional(&mut *conn)
        .await?;
    if !incoming_wins(row.modified_at, stored.as_ref().map(|s| s.modified_at)) {
        return Ok(());
    }
    if let Some(rej) = validate::book_exists(conn, &row.book_id).await? {
        conflicts.push(conflict("user_books", row.id, rej, stored.as_ref()));
        return Ok(());
    }
    let seq = next_seq(conn).await?;
    let sql = if stored.is_none() {
        "INSERT INTO user_books (book_id, status, current_page, started_on, finished_on, rating,
                                 notes, ebook_hash, reader_locator, reader_progress, modified_at,
                                 deleted, server_seq, user_id, id)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)"
    } else {
        "UPDATE user_books SET book_id = ?, status = ?, current_page = ?, started_on = ?,
                               finished_on = ?, rating = ?, notes = ?, ebook_hash = ?,
                               reader_locator = ?, reader_progress = ?, modified_at = ?,
                               deleted = ?, server_seq = ?
         WHERE user_id = ? AND id = ?"
    };
    sqlx::query(sql)
        .bind(&row.book_id)
        .bind(&row.status)
        .bind(row.current_page)
        .bind(&row.started_on)
        .bind(&row.finished_on)
        .bind(row.rating)
        .bind(&row.notes)
        .bind(&row.ebook_hash)
        .bind(&row.reader_locator)
        .bind(row.reader_progress)
        .bind(row.modified_at)
        .bind(row.deleted)
        .bind(seq)
        .bind(user_id)
        .bind(&row.id)
        .execute(conn)
        .await?;
    Ok(())
}

// ----------------------------------------------------- reading_sessions

async fn push_session(
    conn: &mut SqliteConnection,
    user_id: &str,
    row: ReadingSession,
    conflicts: &mut Vec<Conflict>,
) -> Result<(), sqlx::Error> {
    let owner = owner_of(conn, "reading_sessions", &row.id).await?;
    if let Some(rej) = validate::owner(owner.as_deref(), user_id) {
        conflicts.push(conflict::<ReadingSession>(
            "reading_sessions",
            row.id,
            rej,
            None,
        ));
        return Ok(());
    }
    let stored: Option<ReadingSession> =
        sqlx::query_as("SELECT * FROM reading_sessions WHERE id = ?")
            .bind(&row.id)
            .fetch_optional(&mut *conn)
            .await?;
    if !incoming_wins(row.modified_at, stored.as_ref().map(|s| s.modified_at)) {
        return Ok(());
    }
    if let Some(rej) = validate::book_exists(conn, &row.book_id).await? {
        conflicts.push(conflict("reading_sessions", row.id, rej, stored.as_ref()));
        return Ok(());
    }
    let seq = next_seq(conn).await?;
    let sql = if stored.is_none() {
        "INSERT INTO reading_sessions (book_id, date, pages, start_page, end_page, duration_sec,
                                       source, created_at, modified_at, deleted, server_seq,
                                       user_id, id)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)"
    } else {
        "UPDATE reading_sessions SET book_id = ?, date = ?, pages = ?, start_page = ?,
                                     end_page = ?, duration_sec = ?, source = ?, created_at = ?,
                                     modified_at = ?, deleted = ?, server_seq = ?
         WHERE user_id = ? AND id = ?"
    };
    sqlx::query(sql)
        .bind(&row.book_id)
        .bind(&row.date)
        .bind(row.pages)
        .bind(row.start_page)
        .bind(row.end_page)
        .bind(row.duration_sec)
        .bind(&row.source)
        .bind(row.created_at)
        .bind(row.modified_at)
        .bind(row.deleted)
        .bind(seq)
        .bind(user_id)
        .bind(&row.id)
        .execute(conn)
        .await?;
    Ok(())
}

// -------------------------------------------------------- user_settings

async fn push_settings(
    conn: &mut SqliteConnection,
    user_id: &str,
    row: UserSettings,
    conflicts: &mut Vec<Conflict>,
) -> Result<(), sqlx::Error> {
    // `id` must be the token's user id; another user's settings are never
    // revealed.
    let owner = owner_of(conn, "user_settings", &row.id).await?;
    let foreign_id = !crate::ids::same_uuid(&row.id, user_id);
    if let Some(rej) = validate::owner(owner.as_deref(), user_id)
        .or_else(|| foreign_id.then(|| Rejection::new(validate::FORBIDDEN)))
    {
        conflicts.push(conflict::<UserSettings>("user_settings", row.id, rej, None));
        return Ok(());
    }
    let stored: Option<UserSettings> = sqlx::query_as("SELECT * FROM user_settings WHERE id = ?")
        .bind(&row.id)
        .fetch_optional(&mut *conn)
        .await?;
    if !incoming_wins(row.modified_at, stored.as_ref().map(|s| s.modified_at)) {
        return Ok(());
    }
    let seq = next_seq(conn).await?;
    let sql = if stored.is_none() {
        "INSERT INTO user_settings (daily_goal_pages, modified_at, deleted, server_seq, user_id, id)
         VALUES (?, ?, ?, ?, ?, ?)"
    } else {
        "UPDATE user_settings SET daily_goal_pages = ?, modified_at = ?, deleted = ?, server_seq = ?
         WHERE user_id = ? AND id = ?"
    };
    sqlx::query(sql)
        .bind(row.daily_goal_pages)
        .bind(row.modified_at)
        .bind(row.deleted)
        .bind(seq)
        .bind(user_id)
        .bind(&row.id)
        .execute(conn)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::incoming_wins;

    #[test]
    fn lww_rule() {
        assert!(incoming_wins(5, None));
        assert!(incoming_wins(6, Some(5)));
        assert!(!incoming_wins(5, Some(5)), "tie keeps stored");
        assert!(!incoming_wins(4, Some(5)));
    }
}
