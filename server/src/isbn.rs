//! ISBN normalization and checksums.

/// Normalizes user input to an ISBN-13.
///
/// Hyphens and spaces are removed; ISBN-10 (check digit `X` in either case)
/// is validated and converted to ISBN-13. Returns `None` if invalid.
pub fn normalize_isbn(input: &str) -> Option<String> {
    let cleaned: String = input
        .chars()
        .filter(|c| *c != '-' && !c.is_whitespace())
        .collect();
    match cleaned.len() {
        13 if is_valid_isbn13(&cleaned) => Some(cleaned),
        10 => isbn10_to_isbn13(&cleaned),
        _ => None,
    }
}

/// True if `s` is exactly 13 ASCII digits with a valid check digit.
pub fn is_valid_isbn13(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 13 || !b.iter().all(u8::is_ascii_digit) {
        return false;
    }
    isbn13_check_digit(&b[..12]) == b[12] - b'0'
}

/// Check digit (0–9) for the first 12 digits (ASCII) of an ISBN-13.
fn isbn13_check_digit(first12: &[u8]) -> u8 {
    let sum: u32 = first12
        .iter()
        .enumerate()
        .map(|(i, d)| u32::from(d - b'0') * if i % 2 == 0 { 1 } else { 3 })
        .sum();
    ((10 - sum % 10) % 10) as u8
}

/// ISBN-10 check digit (0–10, where 10 is `X`) for the first 9 digits (ASCII).
fn isbn10_check_value(first9: &[u8]) -> u32 {
    let sum: u32 = first9
        .iter()
        .enumerate()
        .map(|(i, d)| u32::from(d - b'0') * (10 - i as u32))
        .sum();
    (11 - sum % 11) % 11
}

fn isbn10_to_isbn13(s: &str) -> Option<String> {
    let b = s.as_bytes();
    if b.len() != 10 || !b[..9].iter().all(u8::is_ascii_digit) {
        return None;
    }
    let check = match b[9] {
        d @ b'0'..=b'9' => u32::from(d - b'0'),
        b'X' | b'x' => 10,
        _ => return None,
    };
    if isbn10_check_value(&b[..9]) != check {
        return None;
    }
    let mut out = Vec::with_capacity(13);
    out.extend_from_slice(b"978");
    out.extend_from_slice(&b[..9]);
    out.push(b'0' + isbn13_check_digit(&out));
    String::from_utf8(out).ok()
}

/// ISBN-10 form of a valid `978`-prefixed ISBN-13 (`979` has no ISBN-10).
pub fn isbn13_to_isbn10(isbn13: &str) -> Option<String> {
    if !is_valid_isbn13(isbn13) || !isbn13.starts_with("978") {
        return None;
    }
    let first9 = &isbn13.as_bytes()[3..12];
    let check = match isbn10_check_value(first9) {
        10 => 'X',
        v => char::from(b'0' + v as u8),
    };
    let mut out = String::with_capacity(10);
    out.push_str(&isbn13[3..12]);
    out.push(check);
    Some(out)
}
