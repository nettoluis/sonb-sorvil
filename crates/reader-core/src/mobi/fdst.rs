//! FDST record: splits the KF8 text into *flows*. Flow 0 is the XHTML text;
//! the others hold CSS, SVG and similar resources referenced as
//! `kindle:flow:XXXX`.
//!
//! Layout: `FDST`, u32 offset of the table (usually 12), u32 flow count, then
//! `count` pairs of u32 `(start, end)` byte offsets into the decompressed text.

use crate::error::malformed;
use crate::util::be_u32;
use crate::ReaderError;

/// Maximum flows accepted from one FDST record.
const MAX_FLOWS: usize = 100_000;

/// Parses an FDST record into `[start, end)` ranges, clamped to `text_len`.
/// Ranges are kept in order; an inverted range becomes empty.
pub fn parse(record: &[u8], text_len: usize) -> Result<Vec<(usize, usize)>, ReaderError> {
    if record.get(..4) != Some(b"FDST".as_slice()) {
        return Err(malformed("missing FDST magic"));
    }
    let table = be_u32(record, 4).ok_or_else(|| malformed("short FDST"))? as usize;
    let count = be_u32(record, 8).ok_or_else(|| malformed("short FDST"))? as usize;
    if count == 0 || count > MAX_FLOWS {
        return Err(malformed("bad FDST flow count"));
    }
    let mut flows = Vec::with_capacity(count);
    for i in 0..count {
        let at = table.saturating_add(i.saturating_mul(8));
        let (Some(start), Some(end)) = (be_u32(record, at), be_u32(record, at.saturating_add(4)))
        else {
            return Err(malformed("truncated FDST table"));
        };
        let start = (start as usize).min(text_len);
        let end = (end as usize).min(text_len).max(start);
        flows.push((start, end));
    }
    Ok(flows)
}

/// Splits `text` into flows; without a usable table the whole text is flow 0.
pub fn split(text: &[u8], ranges: Option<&[(usize, usize)]>) -> Vec<Vec<u8>> {
    match ranges {
        Some(r) if !r.is_empty() => r
            .iter()
            .map(|&(s, e)| text.get(s..e).unwrap_or_default().to_vec())
            .collect(),
        _ => vec![text.to_vec()],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(pairs: &[(u32, u32)]) -> Vec<u8> {
        let mut r = b"FDST".to_vec();
        r.extend(12u32.to_be_bytes());
        r.extend((pairs.len() as u32).to_be_bytes());
        for (s, e) in pairs {
            r.extend(s.to_be_bytes());
            r.extend(e.to_be_bytes());
        }
        r
    }

    #[test]
    fn parses_and_clamps() {
        let r = record(&[(0, 10), (10, 15), (15, 99), (50, 40)]);
        assert_eq!(
            parse(&r, 20).unwrap(),
            vec![(0, 10), (10, 15), (15, 20), (20, 20)]
        );
        for n in 0..r.len() {
            let _ = parse(&r[..n], 20);
        }
        assert!(parse(b"XXXX", 0).is_err());
    }
}
