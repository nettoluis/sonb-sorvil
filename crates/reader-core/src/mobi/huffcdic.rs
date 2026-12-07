//! HUFF/CDIC decompression (MOBI compression 17480), written from the format
//! description on the MobileRead wiki.
//!
//! * `HUFF` record: magic, header length (24), offset of the 256-entry *cache*
//!   table and offset of the 64-entry *base* table (all big-endian `u32`).
//!   A cache entry, indexed by the next 8 bits of input, holds the code length
//!   (bits 0..5), a "terminal" flag (bit 7) and a 24-bit max code (bits 8..32).
//!   The base table holds `(min code, max code)` pairs for code lengths 1..=32,
//!   used when the cache entry is not terminal (codes longer than 8 bits).
//! * `CDIC` records: magic, header length (16), total phrase count, and `bits`;
//!   each record carries up to `1 << bits` phrase offsets. A phrase is a `u16`
//!   (bit 15 = already literal, bits 0..15 = length) followed by its bytes;
//!   non-literal phrases are themselves Huffman-coded and expanded recursively.
//! * Decoding: take the next 32 bits as `code`; the cache entry for its top byte
//!   gives the length (refined through the min-code table if not terminal); the
//!   dictionary index is `(max_code - code) >> (32 - length)`.

use crate::error::malformed;
use crate::util::{be_u16, be_u32};
use crate::ReaderError;

const MAX_RECURSION: u32 = 32;

#[derive(Debug, Clone)]
enum Phrase {
    /// Not yet expanded (Huffman-coded) or literal bytes.
    Raw { data: Vec<u8>, literal: bool },
    /// Being expanded right now (detects cycles).
    Expanding,
    /// Fully expanded bytes.
    Done(Vec<u8>),
}

/// HUFF/CDIC decoder state (the phrase dictionary is memoized as it expands).
#[derive(Debug, Clone)]
pub struct HuffCdic {
    /// (code length, terminal, max code) per top byte.
    cache: Vec<(u32, bool, u64)>,
    min_code: [u64; 33],
    max_code: [u64; 33],
    phrases: Vec<Phrase>,
}

impl HuffCdic {
    /// Builds the decoder from the HUFF record and the CDIC records that follow it.
    pub fn new(huff: &[u8], cdics: &[Vec<u8>]) -> Result<HuffCdic, ReaderError> {
        if huff.get(..4) != Some(b"HUFF".as_slice()) {
            return Err(malformed("bad HUFF magic"));
        }
        let cache_off = be_u32(huff, 8).ok_or_else(|| malformed("HUFF too short"))? as usize;
        let base_off = be_u32(huff, 12).ok_or_else(|| malformed("HUFF too short"))? as usize;
        let mut cache = Vec::with_capacity(256);
        for i in 0..256 {
            let v = be_u32(huff, cache_off.saturating_add(i * 4))
                .ok_or_else(|| malformed("HUFF cache table truncated"))?;
            let len = v & 0x1F;
            let term = v & 0x80 != 0;
            let max24 = u64::from(v >> 8);
            let max = if len == 0 {
                0
            } else {
                ((max24 + 1) << (32 - len)) - 1
            };
            cache.push((len, term, max));
        }
        let mut min_code = [0u64; 33];
        let mut max_code = [0u64; 33];
        for len in 1..=32usize {
            let base = base_off.saturating_add((len - 1) * 8);
            let min = be_u32(huff, base).ok_or_else(|| malformed("HUFF base table truncated"))?;
            let max =
                be_u32(huff, base + 4).ok_or_else(|| malformed("HUFF base table truncated"))?;
            let shift = 32 - len as u32;
            if let Some(slot) = min_code.get_mut(len) {
                *slot = u64::from(min) << shift;
            }
            if let Some(slot) = max_code.get_mut(len) {
                *slot = ((u64::from(max) + 1) << shift) - 1;
            }
        }
        let mut phrases = Vec::new();
        for cdic in cdics {
            if cdic.get(..4) != Some(b"CDIC".as_slice()) {
                return Err(malformed("bad CDIC magic"));
            }
            let total = be_u32(cdic, 8).ok_or_else(|| malformed("CDIC too short"))? as usize;
            let bits = be_u32(cdic, 12).ok_or_else(|| malformed("CDIC too short"))?;
            if bits > 31 {
                return Err(malformed("CDIC bits out of range"));
            }
            let n = (1usize << bits).min(total.saturating_sub(phrases.len()));
            for i in 0..n {
                let off = usize::from(
                    be_u16(cdic, 16 + i * 2).ok_or_else(|| malformed("CDIC offsets truncated"))?,
                );
                let at = 16 + off;
                let blen = be_u16(cdic, at).ok_or_else(|| malformed("CDIC phrase out of range"))?;
                let len = usize::from(blen & 0x7FFF);
                let data = cdic
                    .get(at + 2..at + 2 + len)
                    .ok_or_else(|| malformed("CDIC phrase out of range"))?;
                phrases.push(Phrase::Raw {
                    data: data.to_vec(),
                    literal: blen & 0x8000 != 0,
                });
            }
        }
        Ok(HuffCdic {
            cache,
            min_code,
            max_code,
            phrases,
        })
    }

    /// Number of dictionary phrases loaded.
    pub fn phrase_count(&self) -> usize {
        self.phrases.len()
    }

    /// Decompresses one text record (trailing entries already stripped).
    pub fn decompress(&mut self, data: &[u8], max_out: usize) -> Result<Vec<u8>, ReaderError> {
        let mut out = Vec::new();
        self.unpack(data, 0, &mut out, max_out)?;
        Ok(out)
    }

    fn unpack(
        &mut self,
        data: &[u8],
        depth: u32,
        out: &mut Vec<u8>,
        max_out: usize,
    ) -> Result<(), ReaderError> {
        if depth > MAX_RECURSION {
            return Err(malformed("HUFF/CDIC recursion too deep"));
        }
        let total_bits = data.len() as u64 * 8;
        let mut pos: u64 = 0;
        loop {
            let code = peek32(data, pos);
            let &(mut len, term, mut max) = self
                .cache
                .get((code >> 24) as usize)
                .ok_or_else(|| malformed("HUFF cache index"))?;
            if !term {
                while len < 32
                    && self
                        .min_code
                        .get(len as usize)
                        .is_some_and(|&m| u64::from(code) < m)
                {
                    len += 1;
                }
                max = *self
                    .max_code
                    .get(len as usize)
                    .ok_or_else(|| malformed("HUFF code length"))?;
            }
            if len == 0 {
                return Err(malformed("HUFF zero code length"));
            }
            pos += u64::from(len);
            if pos > total_bits {
                break;
            }
            let index = max
                .checked_sub(u64::from(code))
                .ok_or_else(|| malformed("HUFF code above max"))?
                >> (32 - len);
            let index = usize::try_from(index).map_err(|_| malformed("HUFF index"))?;
            let phrase = self
                .phrases
                .get_mut(index)
                .ok_or_else(|| malformed("HUFF phrase index out of range"))?;
            match std::mem::replace(phrase, Phrase::Expanding) {
                Phrase::Done(bytes) => {
                    out.extend_from_slice(&bytes);
                    self.set_phrase(index, Phrase::Done(bytes));
                }
                Phrase::Raw {
                    data: bytes,
                    literal: true,
                } => {
                    out.extend_from_slice(&bytes);
                    self.set_phrase(index, Phrase::Done(bytes));
                }
                Phrase::Raw {
                    data: coded,
                    literal: false,
                } => {
                    let mut expanded = Vec::new();
                    self.unpack(&coded, depth + 1, &mut expanded, max_out)?;
                    out.extend_from_slice(&expanded);
                    self.set_phrase(index, Phrase::Done(expanded));
                }
                Phrase::Expanding => return Err(malformed("HUFF/CDIC phrase cycle")),
            }
            if out.len() > max_out {
                return Err(ReaderError::TooLarge);
            }
        }
        Ok(())
    }

    fn set_phrase(&mut self, index: usize, phrase: Phrase) {
        if let Some(slot) = self.phrases.get_mut(index) {
            *slot = phrase;
        }
    }
}

/// The 32 bits of `data` starting at bit `pos` (MSB first), zero-padded past the end.
fn peek32(data: &[u8], pos: u64) -> u32 {
    let byte = (pos / 8) as usize;
    let bit = (pos % 8) as u32;
    let mut window: u64 = 0;
    for k in 0..5 {
        let b = byte
            .checked_add(k)
            .and_then(|i| data.get(i))
            .copied()
            .unwrap_or(0);
        window = (window << 8) | u64::from(b);
    }
    // window holds 40 bits; drop the `bit` leading bits and keep the next 32.
    ((window >> (8 - bit)) & 0xFFFF_FFFF) as u32
}

#[cfg(test)]
mod tests {
    use super::peek32;

    #[test]
    fn peek_window() {
        let d = [0b1010_0000, 0xFF, 0x00, 0x0F, 0xF0];
        assert_eq!(peek32(&d, 0), 0xA0FF000F);
        assert_eq!(peek32(&d, 4), 0x0FF000FF);
        assert_eq!(peek32(&[0x80], 1), 0);
    }
}
