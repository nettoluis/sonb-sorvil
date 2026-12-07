-- Sorvil server schema v1.
-- Timestamps are Unix epoch milliseconds (INTEGER). Booleans are 0/1.

CREATE TABLE users (
    id            TEXT PRIMARY KEY,           -- uuidv7
    email         TEXT NOT NULL UNIQUE,       -- trimmed + lowercased
    display_name  TEXT NOT NULL,
    password_hash TEXT NOT NULL,              -- argon2id PHC string
    created_at    INTEGER NOT NULL
);

-- Opaque refresh tokens: only the SHA-256 hash is stored. Rotated on every
-- refresh; all tokens descending from one login share a family_id.
CREATE TABLE refresh_tokens (
    id          TEXT PRIMARY KEY,
    user_id     TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    family_id   TEXT NOT NULL,
    token_hash  TEXT NOT NULL UNIQUE,
    created_at  INTEGER NOT NULL,
    expires_at  INTEGER NOT NULL,
    revoked_at  INTEGER
);
CREATE INDEX refresh_tokens_family ON refresh_tokens(family_id);

-- Global monotonic counter for server_seq (single row).
CREATE TABLE sync_counter (
    id    INTEGER PRIMARY KEY CHECK (id = 1),
    value INTEGER NOT NULL
);
INSERT INTO sync_counter (id, value) VALUES (1, 0);

-- Shared catalog.
CREATE TABLE books (
    id             TEXT PRIMARY KEY,
    isbn13         TEXT,
    isbn10         TEXT,
    title          TEXT NOT NULL,
    subtitle       TEXT,
    authors        TEXT NOT NULL DEFAULT '[]',  -- JSON array of strings
    publisher      TEXT,
    published_year INTEGER,
    page_count     INTEGER,
    language       TEXT,
    cover_url      TEXT,
    description    TEXT,
    created_by     TEXT NOT NULL REFERENCES users(id),
    modified_at    INTEGER NOT NULL,
    deleted        INTEGER NOT NULL DEFAULT 0,
    server_seq     INTEGER NOT NULL UNIQUE
);
-- At most one live book per ISBN-13 (tombstones may share it).
CREATE UNIQUE INDEX books_isbn13_live ON books(isbn13) WHERE isbn13 IS NOT NULL AND deleted = 0;

CREATE TABLE user_books (
    id              TEXT PRIMARY KEY,
    user_id         TEXT NOT NULL REFERENCES users(id),
    book_id         TEXT NOT NULL REFERENCES books(id),
    status          TEXT NOT NULL,
    current_page    INTEGER NOT NULL DEFAULT 0,
    started_on      TEXT,
    finished_on     TEXT,
    rating          INTEGER,
    notes           TEXT,
    ebook_hash      TEXT,
    reader_locator  TEXT,
    reader_progress REAL,
    modified_at     INTEGER NOT NULL,
    deleted         INTEGER NOT NULL DEFAULT 0,
    server_seq      INTEGER NOT NULL UNIQUE
);
CREATE INDEX user_books_user_seq ON user_books(user_id, server_seq);

CREATE TABLE reading_sessions (
    id           TEXT PRIMARY KEY,
    user_id      TEXT NOT NULL REFERENCES users(id),
    book_id      TEXT NOT NULL REFERENCES books(id),
    date         TEXT NOT NULL,
    pages        INTEGER NOT NULL,
    start_page   INTEGER,
    end_page     INTEGER,
    duration_sec INTEGER,
    source       TEXT NOT NULL,
    created_at   INTEGER NOT NULL,
    modified_at  INTEGER NOT NULL,
    deleted      INTEGER NOT NULL DEFAULT 0,
    server_seq   INTEGER NOT NULL UNIQUE
);
CREATE INDEX reading_sessions_user_seq ON reading_sessions(user_id, server_seq);

CREATE TABLE user_settings (
    id               TEXT PRIMARY KEY,          -- = user_id
    user_id          TEXT NOT NULL REFERENCES users(id),
    daily_goal_pages INTEGER NOT NULL DEFAULT 20,
    modified_at      INTEGER NOT NULL,
    deleted          INTEGER NOT NULL DEFAULT 0,
    server_seq       INTEGER NOT NULL UNIQUE
);
CREATE INDEX user_settings_user_seq ON user_settings(user_id, server_seq);

-- ISBN lookups that no provider could resolve (24 h negative cache).
CREATE TABLE isbn_negative_cache (
    isbn13     TEXT PRIMARY KEY,
    checked_at INTEGER NOT NULL
);
