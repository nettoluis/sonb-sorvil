//! Safety limits applied to untrusted input.

/// Maximum decompressed size of one zip entry.
pub const MAX_ZIP_ENTRY: u64 = 64 * 1024 * 1024;
/// Maximum total decompressed size of a zip archive (sum of declared entry sizes).
pub const MAX_ZIP_TOTAL: u64 = 512 * 1024 * 1024;
/// Maximum number of entries in a zip archive.
pub const MAX_ZIP_ENTRIES: usize = 100_000;
/// Maximum HTML element nesting tracked by the normalizer.
pub const MAX_HTML_DEPTH: usize = crate::html::MAX_DEPTH;
/// Maximum size of one PDB record.
pub const MAX_PDB_RECORD: u64 = 64 * 1024 * 1024;
/// Maximum decompressed MOBI text.
pub const MAX_MOBI_TEXT: usize = 128 * 1024 * 1024;
/// Maximum decompressed size of one MOBI text record (nominally 4096).
pub const MAX_MOBI_RECORD_OUT: usize = 64 * 1024;
/// Maximum ratio between the declared MOBI text length and the file size.
pub const MAX_MOBI_TEXT_RATIO: u64 = 64;
/// Maximum number of KF8 fragments (FRAG entries, or fragments of one skeleton).
pub const MAX_KF8_FRAGMENTS: usize = 100_000;
/// Maximum number of KF8 skeletons (SKEL entries).
pub const MAX_KF8_SKELETONS: usize = 100_000;
