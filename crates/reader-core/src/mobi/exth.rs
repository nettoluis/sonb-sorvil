//! EXTH metadata block (follows the MOBI header when `exth_flags & 0x40`).

use crate::util::be_u32;

/// Known EXTH record types.
pub mod tags {
    pub const AUTHOR: u32 = 100;
    pub const PUBLISHER: u32 = 101;
    pub const DESCRIPTION: u32 = 103;
    pub const ISBN: u32 = 104;
    pub const SUBJECT: u32 = 105;
    pub const SOURCE: u32 = 112;
    pub const ASIN: u32 = 113;
    pub const KF8_BOUNDARY: u32 = 121;
    pub const COVER_OFFSET: u32 = 201;
    pub const THUMB_OFFSET: u32 = 202;
    pub const UPDATED_TITLE: u32 = 503;
    pub const LANGUAGE: u32 = 524;
}

/// Parsed EXTH records, in file order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Exth {
    pub records: Vec<(u32, Vec<u8>)>,
}

impl Exth {
    /// Parses an EXTH block starting at `data[0]` (`"EXTH"`). Lenient: stops at the
    /// first record that does not fit. Returns `None` if the magic is missing.
    pub fn parse(data: &[u8]) -> Option<Exth> {
        if data.get(..4) != Some(b"EXTH".as_slice()) {
            return None;
        }
        let count = be_u32(data, 8)? as usize;
        let mut records = Vec::new();
        let mut pos: usize = 12;
        for _ in 0..count.min(100_000) {
            let Some(kind) = be_u32(data, pos) else { break };
            let Some(len) = be_u32(data, pos + 4) else {
                break;
            };
            let len = len as usize;
            if len < 8 {
                break;
            }
            let Some(end) = pos.checked_add(len) else {
                break;
            };
            let Some(value) = data.get(pos + 8..end) else {
                break;
            };
            records.push((kind, value.to_vec()));
            pos = end;
        }
        Some(Exth { records })
    }

    /// First record of the given type.
    pub fn get(&self, kind: u32) -> Option<&[u8]> {
        self.records
            .iter()
            .find(|(k, _)| *k == kind)
            .map(|(_, v)| v.as_slice())
    }

    /// All records of the given type.
    pub fn get_all(&self, kind: u32) -> impl Iterator<Item = &[u8]> {
        self.records
            .iter()
            .filter(move |(k, _)| *k == kind)
            .map(|(_, v)| v.as_slice())
    }

    /// First record of the given type read as a big-endian `u32` (records of other
    /// lengths are right-aligned: 1–4 bytes accepted).
    pub fn get_u32(&self, kind: u32) -> Option<u32> {
        let v = self.get(kind)?;
        if v.is_empty() || v.len() > 4 {
            return None;
        }
        Some(v.iter().fold(0u32, |acc, &b| (acc << 8) | u32::from(b)))
    }
}
