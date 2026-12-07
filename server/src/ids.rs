//! Deterministic IDs shared with the app (see docs/api.md).

use uuid::Uuid;

/// `NS = 8b0e4c3a-6d2f-4b7e-9a51-3c2d1e0f9a7b`
pub const NAMESPACE: Uuid = Uuid::from_u128(0x8b0e4c3a_6d2f_4b7e_9a51_3c2d1e0f9a7b);

/// Book id for a (normalized) ISBN-13: `uuidv5(NS, "isbn:" + isbn13)`.
pub fn book_id_for_isbn13(isbn13: &str) -> Uuid {
    Uuid::new_v5(&NAMESPACE, format!("isbn:{isbn13}").as_bytes())
}

/// User-book id: `uuidv5(NS, "ub:" + user_id + ":" + book_id)`.
pub fn user_book_id(user_id: &str, book_id: &str) -> Uuid {
    Uuid::new_v5(&NAMESPACE, format!("ub:{user_id}:{book_id}").as_bytes())
}

/// Fresh random, time-ordered id.
pub fn new_v7() -> String {
    Uuid::now_v7().to_string()
}

/// Compares two UUID strings semantically (case/format-insensitive).
pub fn same_uuid(a: &str, b: &str) -> bool {
    match (Uuid::parse_str(a), Uuid::parse_str(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => a == b,
    }
}
