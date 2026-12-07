//! MOBI family (MOBI6, KF8/AZW3, combo). The common layer — PDB container,
//! record 0 headers, EXTH, trailing entries, PalmDOC and HUFF/CDIC decompression,
//! image records — is public so it can be reused (KF8, tests, tools).

pub mod exth;
pub mod fdst;
pub mod headers;
pub mod huffcdic;
pub mod indx;
pub(crate) mod kf8;
pub(crate) mod kindle_links;
pub(crate) mod mobi6;
pub mod palmdoc;
pub mod pdb;
pub mod skeleton;
pub mod trailing;

use std::path::Path;
use std::sync::Arc;

use crate::book::Book;
use crate::error::malformed;
use crate::limits::{MAX_MOBI_RECORD_OUT, MAX_MOBI_TEXT, MAX_MOBI_TEXT_RATIO};
use crate::model::Metadata;
use crate::util::{collapse_ws, strip_tags};
use crate::ReaderError;

use exth::tags;
use headers::{compression, Record0};
use huffcdic::HuffCdic;
use pdb::Pdb;

/// Text encoding declared in the MOBI header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextEncoding {
    Cp1252,
    Utf8,
}

/// An opened `BOOKMOBI` database with its record 0 parsed.
#[derive(Debug)]
pub struct MobiFile {
    pub pdb: Pdb,
    pub record0: Record0,
    pub encoding: TextEncoding,
}

impl MobiFile {
    pub fn open(path: &Path) -> Result<MobiFile, ReaderError> {
        MobiFile::from_pdb(Pdb::open(path)?)
    }

    /// Validates the database type and record 0. Encrypted books → `Err(Drm)`.
    pub fn from_pdb(pdb: Pdb) -> Result<MobiFile, ReaderError> {
        if pdb.type_creator() != b"BOOKMOBI" {
            return Err(ReaderError::UnsupportedFormat);
        }
        let record0 = Record0::parse(pdb.record(0)?)?;
        MobiFile::from_parts(pdb, record0)
    }

    /// Builds a `MobiFile` from an already-parsed record 0 (e.g. the KF8 header
    /// record of a combo file, whose record indices are relative to it).
    pub fn from_parts(pdb: Pdb, record0: Record0) -> Result<MobiFile, ReaderError> {
        if record0.palmdoc.encryption != 0 {
            return Err(ReaderError::Drm);
        }
        let encoding = match record0.mobi.text_encoding {
            65001 => TextEncoding::Utf8,
            _ => TextEncoding::Cp1252,
        };
        Ok(MobiFile {
            pdb,
            record0,
            encoding,
        })
    }

    /// MOBI format version (6 for MOBI6, 8 for KF8).
    pub fn version(&self) -> u32 {
        self.record0.mobi.version
    }

    /// EXTH 121: record index of the KF8 part in a combo file.
    pub fn kf8_boundary(&self) -> Option<u32> {
        self.record0
            .exth
            .as_ref()?
            .get_u32(tags::KF8_BOUNDARY)
            .filter(|&v| v != u32::MAX)
    }

    /// Decodes text bytes with the book's encoding (UTF-8 lossy or cp1252).
    pub fn decode(&self, bytes: &[u8]) -> String {
        decode_text(bytes, self.encoding)
    }

    /// Decompresses `count` text records starting at `first` (absolute indices),
    /// stripping trailing entries first, and concatenates the raw bytes.
    pub fn decompress_records(&self, first: usize, count: usize) -> Result<Vec<u8>, ReaderError> {
        self.decompress_records_with(&self.record0, 0, first, count)
    }

    /// Like [`MobiFile::decompress_records`], but compression, trailing-entry
    /// flags and HUFF/CDIC records come from `header`, whose record indices are
    /// relative to record `base` (the KF8 header of a combo file; `base = 0`
    /// for record 0). `first` is absolute.
    pub fn decompress_records_with(
        &self,
        header: &Record0,
        base: usize,
        first: usize,
        count: usize,
    ) -> Result<Vec<u8>, ReaderError> {
        let pd = &header.palmdoc;
        let declared = u64::from(pd.text_length);
        if declared > self.pdb.file_len().saturating_mul(MAX_MOBI_TEXT_RATIO)
            || declared > MAX_MOBI_TEXT as u64
        {
            return Err(malformed("implausible text length"));
        }
        let flags = header.mobi.extra_data_flags;
        let mut huff = match pd.compression {
            compression::NONE | compression::PALMDOC => None,
            compression::HUFF_CDIC => Some(self.load_huff(header, base)?),
            _ => return Err(ReaderError::UnsupportedFormat),
        };
        let mut text = Vec::with_capacity(usize::try_from(declared).unwrap_or(0));
        for index in first..first.saturating_add(count) {
            let record = self.pdb.record(index)?;
            let body = trailing::strip_trailing_entries(&record, flags)?;
            match (&mut huff, pd.compression) {
                (Some(h), _) => text.extend(h.decompress(body, MAX_MOBI_RECORD_OUT)?),
                (None, compression::PALMDOC) => {
                    text.extend(palmdoc::decompress(body, MAX_MOBI_RECORD_OUT)?)
                }
                _ => text.extend_from_slice(body),
            }
            if text.len() > MAX_MOBI_TEXT {
                return Err(ReaderError::TooLarge);
            }
        }
        Ok(text)
    }

    fn load_huff(&self, header: &Record0, base: usize) -> Result<HuffCdic, ReaderError> {
        let m = &header.mobi;
        let first = (m.huff_record_offset as usize).saturating_add(base);
        let count = m.huff_record_count as usize;
        if m.huff_record_offset == 0
            || count == 0
            || first.saturating_add(count) > self.pdb.record_count()
        {
            return Err(malformed("bad HUFF record range"));
        }
        let huff = self.pdb.record(first)?;
        let mut cdics = Vec::with_capacity(count - 1);
        for i in 1..count {
            cdics.push(self.pdb.record(first + i)?);
        }
        HuffCdic::new(&huff, &cdics)
    }

    /// The MOBI6 text: records `1..=record_count`.
    pub fn text(&self) -> Result<Vec<u8>, ReaderError> {
        let count = usize::from(self.record0.palmdoc.record_count);
        if count == 0 || count >= self.pdb.record_count() {
            return Err(malformed("bad text record count"));
        }
        self.decompress_records(1, count)
    }

    /// Absolute record index of image number `n` (1-based, as in `recindex` /
    /// `kindle:embed`).
    pub fn image_record_index(&self, n: u32) -> Option<usize> {
        let first = self.record0.mobi.first_image_index;
        if first == u32::MAX || n == 0 {
            return None;
        }
        let abs = first.checked_add(n - 1)? as usize;
        (abs < self.pdb.record_count()).then_some(abs)
    }

    /// Bytes of an image record (JPEG, PNG, GIF or BMP); other records → `NotFound`.
    pub fn image(&self, abs_index: usize) -> Result<Vec<u8>, ReaderError> {
        let first = self.record0.mobi.first_image_index as usize;
        if abs_index == 0 || abs_index < first {
            return Err(ReaderError::NotFound(format!("rec:{abs_index}")));
        }
        let data = self.pdb.record(abs_index)?;
        let is_image = data.starts_with(&[0xFF, 0xD8])
            || data.starts_with(b"\x89PNG")
            || data.starts_with(b"GIF8")
            || data.starts_with(b"BM");
        if is_image {
            Ok(data)
        } else {
            Err(ReaderError::NotFound(format!("rec:{abs_index}")))
        }
    }

    /// Cover image (EXTH 201, relative to `first_image_index`).
    pub fn cover(&self) -> Option<Vec<u8>> {
        let off = self.record0.exth.as_ref()?.get_u32(tags::COVER_OFFSET)?;
        if off == u32::MAX {
            return None;
        }
        let abs = self.image_record_index(off.checked_add(1)?)?;
        self.image(abs).ok()
    }

    /// Metadata from EXTH (falling back to the full name / PDB name).
    pub fn metadata(&self, fallback_title: &str) -> Metadata {
        let exth = self.record0.exth.clone().unwrap_or_default();
        let strings = |kind: u32| -> Vec<String> {
            exth.get_all(kind)
                .map(|v| collapse_ws(&self.decode(v)))
                .filter(|s| !s.is_empty())
                .collect()
        };
        let first = |kind: u32| strings(kind).into_iter().next();
        let title = first(tags::UPDATED_TITLE)
            .or_else(|| {
                Some(collapse_ws(&self.decode(&self.record0.mobi.full_name)))
                    .filter(|s| !s.is_empty())
            })
            .or_else(|| Some(collapse_ws(self.pdb.name())).filter(|s| !s.is_empty()))
            .unwrap_or_else(|| fallback_title.to_string());
        let mut identifiers = strings(tags::ISBN);
        identifiers.extend(strings(tags::ASIN));
        Metadata {
            title,
            authors: strings(tags::AUTHOR),
            language: first(tags::LANGUAGE).or_else(|| locale_language(self.record0.mobi.locale)),
            publisher: first(tags::PUBLISHER),
            description: exth
                .get(tags::DESCRIPTION)
                .map(|v| strip_tags(&self.decode(v)))
                .filter(|s| !s.is_empty()),
            identifiers,
            subjects: strings(tags::SUBJECT),
        }
    }
}

/// Decodes MOBI text bytes.
pub fn decode_text(bytes: &[u8], encoding: TextEncoding) -> String {
    match encoding {
        TextEncoding::Utf8 => String::from_utf8_lossy(bytes).into_owned(),
        TextEncoding::Cp1252 => encoding_rs::WINDOWS_1252
            .decode_without_bom_handling(bytes)
            .0
            .into_owned(),
    }
}

/// Language code from the MOBI locale field (low byte = Windows primary language id).
fn locale_language(locale: u32) -> Option<String> {
    let code = match locale & 0xFF {
        0x07 => "de",
        0x09 => "en",
        0x0A => "es",
        0x0C => "fr",
        0x10 => "it",
        0x11 => "ja",
        0x13 => "nl",
        0x16 => "pt",
        0x19 => "ru",
        0x04 => "zh",
        _ => return None,
    };
    Some(code.to_string())
}

/// Opens a `BOOKMOBI` file, routing to MOBI6 or KF8.
///
/// - Version ≥ 8 with a SKEL index: standalone KF8; failures (e.g. a truncated
///   download) are returned as errors, not hidden behind a MOBI6 reading of the
///   KF8 text. A version-8 header without KF8 indices is read as MOBI6 (like
///   calibre does for old files with bogus versions).
/// - EXTH 121 (combo): the KF8 part is preferred; if it fails, the MOBI6 part.
pub(crate) fn open(path: &Path) -> Result<Book, ReaderError> {
    let fallback_title = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let file = Arc::new(MobiFile::open(path)?);
    if file.version() >= 8 && kf8::has_kf8_indices(&file.record0) {
        return kf8::open(file, &fallback_title);
    }
    if file.kf8_boundary().is_some() {
        if let Ok(book) = kf8::open_combo(Arc::clone(&file), &fallback_title) {
            return Ok(book);
        }
    }
    mobi6::open(file, &fallback_title)
}
