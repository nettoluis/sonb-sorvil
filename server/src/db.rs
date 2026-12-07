//! SQLite pool, migrations and transaction helpers.

use std::{
    path::{Path, PathBuf},
    str::FromStr,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result};
use sqlx::{
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous},
    Sqlite, SqliteConnection, SqlitePool, Transaction,
};

pub type Tx = Transaction<'static, Sqlite>;

/// Opens (creating if needed) the SQLite database with WAL, foreign keys and
/// a 5 s busy timeout, then runs the embedded migrations.
///
/// Returns the pool and the path of the database file (None for in-memory).
pub async fn connect(database_url: &str) -> Result<(SqlitePool, Option<PathBuf>)> {
    let opts = SqliteConnectOptions::from_str(database_url)
        .with_context(|| format!("invalid DATABASE_URL {database_url:?}"))?
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Normal)
        .foreign_keys(true)
        .busy_timeout(Duration::from_secs(5));

    let filename = opts.get_filename().to_path_buf();
    let in_memory = filename.as_os_str().is_empty() || filename == Path::new(":memory:");
    let db_path = if in_memory {
        None
    } else {
        if let Some(parent) = filename.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("creating database directory {}", parent.display()))?;
        }
        Some(filename)
    };

    let pool = SqlitePoolOptions::new()
        .max_connections(8)
        .connect_with(opts)
        .await
        .context("opening SQLite database")?;

    sqlx::migrate!("./migrations")
        .run(&pool)
        .await
        .context("running migrations")?;

    Ok((pool, db_path))
}

/// Starts a write transaction with `BEGIN IMMEDIATE`, so the write lock is
/// taken up front (no deferred read→write upgrade, no SQLITE_BUSY_SNAPSHOT).
pub async fn begin_immediate(pool: &SqlitePool) -> Result<Tx, sqlx::Error> {
    pool.begin_with("BEGIN IMMEDIATE").await
}

/// Next value of the global `server_seq` counter. Must run inside a write
/// transaction so seq assignment and commit are atomic.
pub async fn next_seq(conn: &mut SqliteConnection) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("UPDATE sync_counter SET value = value + 1 WHERE id = 1 RETURNING value")
        .fetch_one(conn)
        .await
}

/// Current wall-clock time in Unix epoch milliseconds.
pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
