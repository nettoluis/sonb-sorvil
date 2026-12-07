//! Pull: rows visible to the user with `server_seq > cursor`, in seq order,
//! `PAGE_SIZE + 1` fetched to compute `has_more`. Rows written by the same
//! request are included (echo) so the cursor never skips anything.

use sqlx::SqliteConnection;

use super::{Book, Changes, ReadingSession, UserBook, UserSettings, WithSeq, PAGE_SIZE};

pub struct Page {
    pub changes: Changes,
    pub cursor: i64,
    pub has_more: bool,
}

enum Item {
    Book(Book),
    UserBook(UserBook),
    Session(ReadingSession),
    Settings(UserSettings),
}

/// Each table contributes at most `PAGE_SIZE + 1` rows; the global first
/// `PAGE_SIZE + 1` by seq are necessarily among them.
pub async fn pull(
    conn: &mut SqliteConnection,
    user_id: &str,
    cursor: i64,
) -> Result<Page, sqlx::Error> {
    let limit = (PAGE_SIZE + 1) as i64;
    let mut items: Vec<(i64, Item)> = Vec::new();

    let books: Vec<WithSeq<Book>> =
        sqlx::query_as("SELECT * FROM books WHERE server_seq > ? ORDER BY server_seq LIMIT ?")
            .bind(cursor)
            .bind(limit)
            .fetch_all(&mut *conn)
            .await?;
    items.extend(books.into_iter().map(|r| (r.seq, Item::Book(r.row))));

    let user_books: Vec<WithSeq<UserBook>> = sqlx::query_as(
        "SELECT * FROM user_books WHERE user_id = ? AND server_seq > ? ORDER BY server_seq LIMIT ?",
    )
    .bind(user_id)
    .bind(cursor)
    .bind(limit)
    .fetch_all(&mut *conn)
    .await?;
    items.extend(
        user_books
            .into_iter()
            .map(|r| (r.seq, Item::UserBook(r.row))),
    );

    let sessions: Vec<WithSeq<ReadingSession>> = sqlx::query_as(
        "SELECT * FROM reading_sessions WHERE user_id = ? AND server_seq > ? ORDER BY server_seq LIMIT ?",
    )
    .bind(user_id)
    .bind(cursor)
    .bind(limit)
    .fetch_all(&mut *conn)
    .await?;
    items.extend(sessions.into_iter().map(|r| (r.seq, Item::Session(r.row))));

    let settings: Vec<WithSeq<UserSettings>> = sqlx::query_as(
        "SELECT * FROM user_settings WHERE user_id = ? AND server_seq > ? ORDER BY server_seq LIMIT ?",
    )
    .bind(user_id)
    .bind(cursor)
    .bind(limit)
    .fetch_all(&mut *conn)
    .await?;
    items.extend(settings.into_iter().map(|r| (r.seq, Item::Settings(r.row))));

    items.sort_unstable_by_key(|(seq, _)| *seq);
    let has_more = items.len() > PAGE_SIZE;
    items.truncate(PAGE_SIZE);
    let new_cursor = items.last().map_or(cursor, |(seq, _)| *seq);

    let mut changes = Changes::default();
    for (_, item) in items {
        match item {
            Item::Book(b) => changes.books.push(b),
            Item::UserBook(u) => changes.user_books.push(u),
            Item::Session(s) => changes.reading_sessions.push(s),
            Item::Settings(s) => changes.user_settings.push(s),
        }
    }
    Ok(Page {
        changes,
        cursor: new_cursor,
        has_more,
    })
}
