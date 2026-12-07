//! PalmDOC (LZ77 variant) decompression.
//!
//! Byte codes: `0x00` and `0x09..=0x7F` literal; `0x01..=0x08` copy the next N bytes
//! verbatim; `0x80..=0xBF` + next byte = back-reference (11-bit distance, 3-bit
//! length − 3); `0xC0..=0xFF` = space followed by `byte ^ 0x80`.

use crate::error::malformed;
use crate::ReaderError;

/// Decompresses one record; fails if the output would exceed `max_out` bytes.
pub fn decompress(input: &[u8], max_out: usize) -> Result<Vec<u8>, ReaderError> {
    let mut out: Vec<u8> = Vec::with_capacity(input.len().saturating_mul(2).min(max_out));
    let mut i = 0usize;
    while let Some(&c) = input.get(i) {
        i += 1;
        match c {
            0x00 | 0x09..=0x7F => out.push(c),
            0x01..=0x08 => {
                let n = usize::from(c);
                // Lenient on a run truncated by the end of the record.
                let end = (i + n).min(input.len());
                out.extend_from_slice(input.get(i..end).unwrap_or(&[]));
                i = end;
            }
            0x80..=0xBF => {
                let Some(&c2) = input.get(i) else { break };
                i += 1;
                let v = (u16::from(c) << 8 | u16::from(c2)) & 0x3FFF;
                let dist = usize::from(v >> 3);
                let len = usize::from(v & 0x7) + 3;
                if dist == 0 {
                    return Err(malformed("PalmDOC zero distance"));
                }
                let start = out
                    .len()
                    .checked_sub(dist)
                    .ok_or_else(|| malformed("PalmDOC distance before start"))?;
                for k in 0..len {
                    let b = *out
                        .get(start + k)
                        .ok_or_else(|| malformed("PalmDOC bad back-reference"))?;
                    out.push(b);
                }
            }
            0xC0..=0xFF => {
                out.push(b' ');
                out.push(c ^ 0x80);
            }
        }
        if out.len() > max_out {
            return Err(ReaderError::TooLarge);
        }
    }
    Ok(out)
}
