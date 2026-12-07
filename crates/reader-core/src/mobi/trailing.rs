//! Trailing entries appended to MOBI text records (`extra_data_flags`).
//!
//! Each set bit 1..15 adds one entry whose total size is stored as a
//! backward-encoded variable-width integer at its very end; bit 0 adds the
//! multibyte-overlap entry, closest to the text, whose size is `(last byte & 3) + 1`.
//! They must be removed *before* decompression — leaving them in is the classic
//! cause of garbage at record boundaries.

use crate::error::malformed;
use crate::ReaderError;

/// Reads a backward-encoded varint ending at `data.len()` (last byte = least
/// significant 7 bits; the byte with the high bit set is the first one).
fn backward_varint(data: &[u8]) -> u32 {
    let mut value: u32 = 0;
    let mut shift = 0;
    for b in data.iter().rev().take(4) {
        value |= u32::from(b & 0x7F) << shift;
        shift += 7;
        if b & 0x80 != 0 {
            break;
        }
    }
    value
}

/// Total size of the trailing entries of `record`.
pub fn trailing_size(record: &[u8], flags: u16) -> Result<usize, ReaderError> {
    let mut end = record.len();
    // Entries for bits 15..1, processed from the highest set bit down; each one
    // describes its own size, so only their count matters.
    for bit in (1..16).rev() {
        if flags & (1 << bit) != 0 {
            let size = backward_varint(record.get(..end).unwrap_or(&[])) as usize;
            end = end
                .checked_sub(size)
                .ok_or_else(|| malformed("trailing entry larger than record"))?;
        }
    }
    if flags & 1 != 0 {
        let last = record
            .get(..end)
            .and_then(|r| r.last())
            .ok_or_else(|| malformed("missing multibyte trailing entry"))?;
        let size = usize::from(last & 0x3) + 1;
        end = end
            .checked_sub(size)
            .ok_or_else(|| malformed("multibyte entry larger than record"))?;
    }
    Ok(record.len() - end)
}

/// `record` without its trailing entries.
pub fn strip_trailing_entries(record: &[u8], flags: u16) -> Result<&[u8], ReaderError> {
    let size = trailing_size(record, flags)?;
    record
        .get(..record.len() - size)
        .ok_or_else(|| malformed("bad trailing entries"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_multibyte_and_tbs() {
        // text "abc" + multibyte entry (2 overlap bytes + size byte 0b10)
        // + TBS entry of 3 bytes (2 payload + size 0x83)
        let rec = [b'a', b'b', b'c', 0xA9, 0xB1, 0x02, 0x11, 0x22, 0x83];
        assert_eq!(strip_trailing_entries(&rec, 0b11).unwrap(), b"abc");
        assert_eq!(strip_trailing_entries(&rec[..6], 0b01).unwrap(), b"abc");
    }

    #[test]
    fn multi_byte_varint() {
        // size 202 = 0x81 0x4A (forward), 200 payload bytes before it
        let mut rec = b"text".to_vec();
        rec.extend(std::iter::repeat_n(0x55, 200));
        rec.extend([0x81, 0x4A]);
        assert_eq!(strip_trailing_entries(&rec, 0b10).unwrap(), b"text");
    }

    #[test]
    fn oversized_entry_is_error() {
        assert!(strip_trailing_entries(&[0x8F], 0b10).is_err());
        assert!(strip_trailing_entries(&[], 0b01).is_err());
    }
}
