//! INDX records: the generic index structure of MOBI/KF8 (SKEL, FRAG, NCX, guide).
//!
//! Layout (all integers big-endian):
//! - The *header record* starts with `INDX` and a header whose words are
//!   `len, _, type, _, idxt_start, count, encoding, language, total, ordt, ligt,
//!   nligt, ncncx` (from offset 4). `count` is the number of *data records*
//!   that follow it, `ncncx` the number of CNCX string records after those.
//!   The TAGX table sits at offset `len` of the header record.
//! - TAGX: `TAGX`, total length, control-byte count, then 4-byte entries
//!   `(tag, values per entry, bit mask, end flag)`; an entry with the end flag
//!   set closes the current control byte.
//! - Each data record has its own INDX header; at `idxt_start` an `IDXT` table
//!   lists `count` u16 offsets of the entries. An entry is a length-prefixed key
//!   followed by the control bytes and the tag values (forward varints).
//! - CNCX records hold length-prefixed strings addressed by
//!   `record_number * 0x10000 + offset`.
//!
//! Every read is bounds-checked; malformed data yields `Err` or fewer entries,
//! never a panic.

use crate::error::malformed;
use crate::util::{be_u16, be_u32};
use crate::ReaderError;

/// "No index" marker used by MOBI headers.
pub const NULL_INDEX: u32 = u32::MAX;

/// Upper bound on index data records (and CNCX records) read for one index.
const MAX_INDEX_RECORDS: u32 = 4096;
/// IDXT offsets are u16, so one data record cannot address more entries than this.
const MAX_ENTRIES_PER_RECORD: usize = u16::MAX as usize;
/// Total entries across an index (real books have at most a few thousand).
const MAX_INDEX_ENTRIES: usize = 500_000;

/// Decoded INDX header (the fields used by the reader).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct IndxHeader {
    pub header_len: u32,
    pub index_type: u32,
    pub idxt_start: u32,
    pub count: u32,
    pub encoding: u32,
    pub total: u32,
    pub ncncx: u32,
}

impl IndxHeader {
    pub fn parse(record: &[u8]) -> Result<IndxHeader, ReaderError> {
        if record.get(..4) != Some(b"INDX".as_slice()) {
            return Err(malformed("missing INDX magic"));
        }
        let word = |off: usize| be_u32(record, off).ok_or_else(|| malformed("short INDX header"));
        Ok(IndxHeader {
            header_len: word(4)?,
            index_type: word(12)?,
            idxt_start: word(20)?,
            count: word(24)?,
            encoding: word(28)?,
            total: word(36)?,
            ncncx: be_u32(record, 52).unwrap_or(0),
        })
    }
}

/// One TAGX entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TagxEntry {
    pub tag: u8,
    pub values_per_entry: u8,
    pub mask: u8,
    pub end_flag: u8,
}

/// The TAGX table of an index.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Tagx {
    pub control_byte_count: usize,
    pub entries: Vec<TagxEntry>,
}

impl Tagx {
    /// Parses a TAGX section starting at `data[0]`.
    pub fn parse(data: &[u8]) -> Result<Tagx, ReaderError> {
        if data.get(..4) != Some(b"TAGX".as_slice()) {
            return Err(malformed("missing TAGX"));
        }
        let len = be_u32(data, 4).ok_or_else(|| malformed("short TAGX"))? as usize;
        let control_byte_count = be_u32(data, 8).ok_or_else(|| malformed("short TAGX"))? as usize;
        if control_byte_count > 64 {
            return Err(malformed("implausible TAGX control byte count"));
        }
        let body = data
            .get(12..len.min(data.len()).max(12))
            .unwrap_or_default();
        let entries = body
            .as_chunks::<4>()
            .0
            .iter()
            .map(|&[tag, values_per_entry, mask, end_flag]| TagxEntry {
                tag,
                values_per_entry,
                mask,
                end_flag,
            })
            .collect();
        Ok(Tagx {
            control_byte_count,
            entries,
        })
    }
}

/// Forward-encoded variable-width integer: 7 bits per byte, most significant
/// group first, the last byte has its high bit set. Returns `(value, bytes used)`.
pub fn forward_varint(data: &[u8], pos: usize) -> Option<(u64, usize)> {
    let mut value: u64 = 0;
    let mut used = 0usize;
    loop {
        let b = *data.get(pos.checked_add(used)?)?;
        used += 1;
        value = (value << 7) | u64::from(b & 0x7F);
        if b & 0x80 != 0 {
            return Some((value, used));
        }
        if used >= 9 {
            // Longer than any value an index stores: treat as corrupt.
            return None;
        }
    }
}

/// Decodes the tag values of one entry (`data` starts at its control bytes).
/// Returns `(tag, values)` pairs in TAGX order of appearance.
pub fn decode_tags(tagx: &Tagx, data: &[u8]) -> Vec<(u8, Vec<u64>)> {
    struct Pending {
        tag: u8,
        per_entry: usize,
        /// Number of value groups, or ...
        count: Option<usize>,
        /// ... number of bytes holding the values.
        bytes: Option<usize>,
    }
    let cbc = tagx.control_byte_count;
    let Some(control) = data.get(..cbc) else {
        return Vec::new();
    };
    let mut pos = cbc;
    let mut ci = 0usize;
    let mut pending = Vec::new();
    for e in &tagx.entries {
        if e.end_flag & 1 != 0 {
            ci += 1;
            continue;
        }
        let Some(&cb) = control.get(ci) else { break };
        let value = cb & e.mask;
        if value == 0 {
            continue;
        }
        let per_entry = usize::from(e.values_per_entry);
        if value == e.mask && e.mask.count_ones() > 1 {
            // All bits set on a multi-bit mask: a varint with the byte length
            // of the values follows.
            let Some((n, used)) = forward_varint(data, pos) else {
                break;
            };
            pos += used;
            pending.push(Pending {
                tag: e.tag,
                per_entry,
                count: None,
                bytes: Some(usize::try_from(n).unwrap_or(usize::MAX)),
            });
        } else {
            let count = usize::from(value >> e.mask.trailing_zeros());
            pending.push(Pending {
                tag: e.tag,
                per_entry,
                count: Some(count),
                bytes: None,
            });
        }
    }
    let mut out = Vec::with_capacity(pending.len());
    'tags: for p in pending {
        let mut values = Vec::new();
        if let Some(count) = p.count {
            for _ in 0..count.saturating_mul(p.per_entry) {
                let Some((v, used)) = forward_varint(data, pos) else {
                    out.push((p.tag, values));
                    break 'tags;
                };
                pos += used;
                values.push(v);
            }
        } else if let Some(bytes) = p.bytes {
            let end = pos.saturating_add(bytes).min(data.len());
            while pos < end {
                let Some((v, used)) = forward_varint(data, pos) else {
                    out.push((p.tag, values));
                    break 'tags;
                };
                pos += used;
                values.push(v);
            }
        }
        out.push((p.tag, values));
    }
    out
}

/// One index entry: its key (raw bytes) and tag values.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct IndexEntry {
    pub key: Vec<u8>,
    pub tags: Vec<(u8, Vec<u64>)>,
}

impl IndexEntry {
    /// Values of `tag`, if present.
    pub fn values(&self, tag: u8) -> Option<&[u64]> {
        self.tags
            .iter()
            .find(|(t, _)| *t == tag)
            .map(|(_, v)| v.as_slice())
    }

    /// `index`-th value of `tag`.
    pub fn value(&self, tag: u8, index: usize) -> Option<u64> {
        self.values(tag)?.get(index).copied()
    }

    /// The key as text (lossy).
    pub fn key_str(&self) -> String {
        String::from_utf8_lossy(&self.key).into_owned()
    }
}

/// A fully read index: its entries in file order plus the CNCX string records.
#[derive(Debug, Clone, Default)]
pub struct Index {
    pub header: IndxHeader,
    pub tagx: Tagx,
    pub entries: Vec<IndexEntry>,
    pub cncx: Vec<Vec<u8>>,
}

impl Index {
    /// Raw bytes of the CNCX string at `offset` (`record * 0x10000 + pos`).
    pub fn cncx_bytes(&self, offset: u64) -> Option<&[u8]> {
        let record = self.cncx.get(usize::try_from(offset >> 16).ok()?)?;
        let pos = usize::try_from(offset & 0xFFFF).ok()?;
        let (len, used) = forward_varint(record, pos)?;
        let start = pos.checked_add(used)?;
        let end = start.checked_add(usize::try_from(len).ok()?)?;
        record.get(start..end)
    }
}

/// Parses the entries of one index data record.
pub fn parse_data_record(record: &[u8], tagx: &Tagx) -> Result<Vec<IndexEntry>, ReaderError> {
    let header = IndxHeader::parse(record)?;
    let idxt = header.idxt_start as usize;
    if record.get(idxt..idxt.saturating_add(4)) != Some(b"IDXT".as_slice()) {
        return Err(malformed("missing IDXT"));
    }
    let count = header.count as usize;
    if count > MAX_ENTRIES_PER_RECORD {
        return Err(ReaderError::TooLarge);
    }
    let mut offsets = Vec::with_capacity(count.min(record.len() / 2) + 1);
    for j in 0..count {
        let Some(off) = be_u16(record, idxt + 4 + 2 * j) else {
            return Err(malformed("truncated IDXT"));
        };
        offsets.push(usize::from(off));
    }
    offsets.push(idxt);
    let mut entries = Vec::with_capacity(count);
    for w in offsets.windows(2) {
        let (Some(&start), Some(&end)) = (w.first(), w.get(1)) else {
            continue;
        };
        let Some(entry) = record.get(start..end.max(start)) else {
            return Err(malformed("index entry out of range"));
        };
        let Some((&key_len, rest)) = entry.split_first() else {
            continue;
        };
        let key_len = usize::from(key_len);
        let key = rest.get(..key_len).unwrap_or(rest).to_vec();
        let data = rest.get(key_len..).unwrap_or_default();
        entries.push(IndexEntry {
            key,
            tags: decode_tags(tagx, data),
        });
    }
    Ok(entries)
}

/// Reads the index whose header record is `first` through `record` (which maps
/// an index-relative record number to its bytes). CNCX records that cannot be
/// read are skipped (labels then resolve to nothing).
pub fn read_index(
    record: &dyn Fn(usize) -> Result<Vec<u8>, ReaderError>,
    first: usize,
) -> Result<Index, ReaderError> {
    let head = record(first)?;
    let header = IndxHeader::parse(&head)?;
    let tagx_start = header.header_len as usize;
    let tagx = Tagx::parse(head.get(tagx_start..).unwrap_or_default())?;
    if header.count > MAX_INDEX_RECORDS {
        return Err(malformed("too many index records"));
    }
    let count = header.count as usize;
    let mut entries = Vec::new();
    for i in 1..=count {
        let data = record(first.saturating_add(i))?;
        entries.extend(parse_data_record(&data, &tagx)?);
        if entries.len() > MAX_INDEX_ENTRIES {
            return Err(ReaderError::TooLarge);
        }
    }
    let mut cncx = Vec::new();
    for k in 0..header.ncncx.min(MAX_INDEX_RECORDS) as usize {
        match record(first.saturating_add(count + 1 + k)) {
            Ok(r) => cncx.push(r),
            Err(_) => break,
        }
    }
    Ok(Index {
        header,
        tagx,
        entries,
        cncx,
    })
}

#[cfg(test)]
mod tests {
    /// A data record whose IDXT claims more entries than u16 offsets can address
    /// must be rejected before allocating per-entry storage (hostile-input cost).
    #[test]
    fn data_record_with_too_many_entries_is_rejected() {
        let count: u32 = 70_000;
        let idxt_start: u32 = 64;
        let mut rec = vec![0u8; idxt_start as usize];
        rec[..4].copy_from_slice(b"INDX");
        rec[4..8].copy_from_slice(&idxt_start.to_be_bytes()); // header_len
        rec[20..24].copy_from_slice(&idxt_start.to_be_bytes());
        rec[24..28].copy_from_slice(&count.to_be_bytes());
        rec.extend_from_slice(b"IDXT");
        rec.extend(std::iter::repeat_n([0u8, 8u8], count as usize).flatten());
        let mut tagx = b"TAGX".to_vec();
        tagx.extend_from_slice(&12u32.to_be_bytes());
        tagx.extend_from_slice(&1u32.to_be_bytes());
        let tagx = Tagx::parse(&tagx).expect("tagx");
        assert!(parse_data_record(&rec, &tagx).is_err());
    }

    use super::*;

    #[test]
    fn varints() {
        assert_eq!(forward_varint(&[0x81], 0), Some((1, 1)));
        assert_eq!(forward_varint(&[0x01, 0x80], 0), Some((128, 2)));
        assert_eq!(forward_varint(&[0x01], 0), None);
        assert_eq!(forward_varint(&[0x00; 12], 0), None);
        assert_eq!(forward_varint(&[], 3), None);
    }

    #[test]
    fn multi_bit_mask_with_byte_length() {
        // Tag 6, 2 values per entry, mask 0b1100 fully set → byte-length varint.
        let tagx = Tagx {
            control_byte_count: 1,
            entries: vec![
                TagxEntry {
                    tag: 1,
                    values_per_entry: 1,
                    mask: 0b0011,
                    end_flag: 0,
                },
                TagxEntry {
                    tag: 6,
                    values_per_entry: 2,
                    mask: 0b1100,
                    end_flag: 0,
                },
                TagxEntry {
                    tag: 0,
                    values_per_entry: 0,
                    mask: 0,
                    end_flag: 1,
                },
            ],
        };
        // control: tag1 count 1 (0b01), tag6 all bits (0b11 << 2).
        let data = [0b1101, 0x83, 0x85, 0x81, 0x82, 0x83];
        // byte length varint (3) comes first, then tag 1 values, then tag 6.
        let tags = decode_tags(&tagx, &data);
        assert_eq!(tags, vec![(1, vec![5]), (6, vec![1, 2, 3])]);
        // Truncated data never panics.
        for n in 0..data.len() {
            let _ = decode_tags(&tagx, &data[..n]);
        }
    }
}
