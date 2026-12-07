//! Record 0: PalmDOC header + MOBI header (+ EXTH).
//!
//! Offsets below are absolute within record 0 (the MOBI header starts at 16).

use crate::error::malformed;
use crate::mobi::exth::Exth;
use crate::util::{be_u16, be_u32};
use crate::ReaderError;

/// PalmDOC compression values.
pub mod compression {
    pub const NONE: u16 = 1;
    pub const PALMDOC: u16 = 2;
    pub const HUFF_CDIC: u16 = 17480;
}

/// First 16 bytes of record 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PalmDocHeader {
    pub compression: u16,
    pub text_length: u32,
    pub record_count: u16,
    pub record_size: u16,
    pub encryption: u16,
}

/// The MOBI header fields used by MOBI6 and KF8.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MobiHeader {
    pub header_length: u32,
    pub mobi_type: u32,
    pub text_encoding: u32,
    pub unique_id: u32,
    pub version: u32,
    pub first_non_book_index: u32,
    pub full_name: Vec<u8>,
    pub locale: u32,
    pub first_image_index: u32,
    pub huff_record_offset: u32,
    pub huff_record_count: u32,
    pub exth_flags: u32,
    /// Trailing-entry flags (record 0 offset 0xF2; only when header_length ≥ 0xE4).
    pub extra_data_flags: u16,
}

/// Parsed record 0. `raw` is kept so KF8 code can read further fields
/// (FDST, SKEL/FRAG/NCX indices...) with [`Record0::u32_at`].
#[derive(Debug, Clone)]
pub struct Record0 {
    pub raw: Vec<u8>,
    pub palmdoc: PalmDocHeader,
    pub mobi: MobiHeader,
    pub exth: Option<Exth>,
}

const MOBI_START: usize = 16;
/// Absolute offset of `extra_data_flags` in record 0 (MOBI-header offset 0xE2).
/// Verified against calibre's reader and the real samples.
pub const EXTRA_DATA_FLAGS_OFFSET: usize = 0xF2;

impl Record0 {
    pub fn parse(raw: Vec<u8>) -> Result<Record0, ReaderError> {
        if raw.len() < MOBI_START {
            return Err(malformed("record 0 too short"));
        }
        let palmdoc = PalmDocHeader {
            compression: be_u16(&raw, 0).unwrap_or(0),
            text_length: be_u32(&raw, 4).unwrap_or(0),
            record_count: be_u16(&raw, 8).unwrap_or(0),
            record_size: be_u16(&raw, 10).unwrap_or(0),
            encryption: be_u16(&raw, 12).unwrap_or(0),
        };
        if raw.get(MOBI_START..MOBI_START + 4) != Some(b"MOBI".as_slice()) {
            return Err(malformed("missing MOBI header"));
        }
        let header_length = be_u32(&raw, 20).unwrap_or(0);
        let header_end =
            (MOBI_START as u64 + u64::from(header_length)).min(raw.len() as u64) as usize;
        // A field is valid only if it lies inside the declared header.
        let field32 = |off: usize| -> Option<u32> {
            if off + 4 <= header_end {
                be_u32(&raw, off)
            } else {
                None
            }
        };
        let full_name = match (field32(0x54), field32(0x58)) {
            (Some(off), Some(len)) => {
                let off = off as usize;
                let end = off.saturating_add(len as usize);
                raw.get(off..end).map(<[u8]>::to_vec).unwrap_or_default()
            }
            _ => Vec::new(),
        };
        let extra_data_flags = if header_length >= 0xE4 && EXTRA_DATA_FLAGS_OFFSET + 2 <= header_end
        {
            be_u16(&raw, EXTRA_DATA_FLAGS_OFFSET).unwrap_or(0)
        } else {
            0
        };
        let mobi = MobiHeader {
            header_length,
            mobi_type: field32(0x18).unwrap_or(0),
            text_encoding: field32(0x1C).unwrap_or(1252),
            unique_id: field32(0x20).unwrap_or(0),
            version: field32(0x24).unwrap_or(0),
            first_non_book_index: field32(0x50).unwrap_or(u32::MAX),
            full_name,
            locale: field32(0x5C).unwrap_or(0),
            first_image_index: field32(0x6C).unwrap_or(u32::MAX),
            huff_record_offset: field32(0x70).unwrap_or(0),
            huff_record_count: field32(0x74).unwrap_or(0),
            exth_flags: field32(0x80).unwrap_or(0),
            extra_data_flags,
        };
        let exth = if mobi.exth_flags & 0x40 != 0 {
            let start = MOBI_START.saturating_add(header_length as usize);
            raw.get(start..).and_then(Exth::parse)
        } else {
            None
        };
        Ok(Record0 {
            raw,
            palmdoc,
            mobi,
            exth,
        })
    }

    /// Big-endian `u32` at an absolute record-0 offset.
    pub fn u32_at(&self, offset: usize) -> Option<u32> {
        be_u32(&self.raw, offset)
    }

    /// Big-endian `u16` at an absolute record-0 offset.
    pub fn u16_at(&self, offset: usize) -> Option<u16> {
        be_u16(&self.raw, offset)
    }
}
