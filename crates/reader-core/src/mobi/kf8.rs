//! KF8 (AZW3) — extension point for Task 4b. Not implemented yet: every entry
//! point returns [`ReaderError::UnsupportedFormat`].
//!
//! How to plug KF8 in without touching the public API:
//! 1. `open` receives the already-validated [`MobiFile`] (PDB, record 0, EXTH,
//!    encoding; DRM already rejected). For a pure KF8 file record 0 is the KF8
//!    header; for a combo file (`open_combo`) the KF8 header is record
//!    `file.kf8_boundary()` — parse it with `Record0::parse(file.pdb.record(b)?)`
//!    and offset every record index by `b`.
//! 2. Text: `MobiFile::decompress_records(first, count)` already strips trailing
//!    entries and handles PalmDOC / HUFF-CDIC. Extra header fields (FDST, SKEL,
//!    FRAG, NCX indices) can be read with `Record0::u32_at`.
//! 3. Rebuild the XHTML files (SKEL + FRAG from INDX records, FDST flows), then
//!    implement `crate::book::Source` where each chapter normalizes its XHTML with
//!    `crate::html::normalize(text, &resolver)`. The resolver maps
//!    `kindle:pos:fid:XXXX:off:YYYY` to `crate::book::internal_link(lookup, chapter,
//!    Some(anchor))` and `kindle:embed:XXXX` (base-32) to `rec:{index}` via
//!    `MobiFile::image_record_index`; `resource("rec:N")` → `MobiFile::image(N)`.
//! 4. Build the TOC from the KF8 NCX index as `RawTocEntry { chapter, anchor }`
//!    and return `Book::build(Format::Kf8, file.metadata(..), Box::new(src), toc)`.
//!
//! `mobi::open` already routes version ≥ 8 here and tries `open_combo` first for
//! combo files, falling back to MOBI6 when it fails.

use std::sync::Arc;

use crate::book::Book;
use crate::mobi::MobiFile;
use crate::ReaderError;

/// Opens a pure KF8 file (MOBI version ≥ 8).
pub(crate) fn open(_file: Arc<MobiFile>, _fallback_title: &str) -> Result<Book, ReaderError> {
    Err(ReaderError::UnsupportedFormat)
}

/// Opens the KF8 part of a combo MOBI6+KF8 file.
pub(crate) fn open_combo(_file: Arc<MobiFile>, _fallback_title: &str) -> Result<Book, ReaderError> {
    Err(ReaderError::UnsupportedFormat)
}
