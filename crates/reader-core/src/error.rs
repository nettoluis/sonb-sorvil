use std::fmt;

/// Every failure of the reading engine. Parsing never panics; it returns one of these.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReaderError {
    /// I/O failure reading the book file.
    Io(String),
    /// Not an EPUB / MOBI file, or an unsupported variant (e.g. unknown compression).
    UnsupportedFormat,
    /// The book is DRM-protected (encrypted EPUB or MOBI with encryption != 0).
    Drm,
    /// The file is corrupt or violates the format.
    Malformed(String),
    /// A section, resource or entry does not exist.
    NotFound(String),
    /// A safety limit was exceeded (zip bomb, absurd sizes).
    TooLarge,
}

impl fmt::Display for ReaderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ReaderError::Io(m) => write!(f, "I/O error: {m}"),
            ReaderError::UnsupportedFormat => write!(f, "unsupported format"),
            ReaderError::Drm => write!(f, "book is DRM-protected"),
            ReaderError::Malformed(m) => write!(f, "malformed book: {m}"),
            ReaderError::NotFound(m) => write!(f, "not found: {m}"),
            ReaderError::TooLarge => write!(f, "book exceeds safety limits"),
        }
    }
}

impl std::error::Error for ReaderError {}

impl From<std::io::Error> for ReaderError {
    fn from(e: std::io::Error) -> Self {
        ReaderError::Io(e.to_string())
    }
}

pub(crate) fn malformed(msg: impl Into<String>) -> ReaderError {
    ReaderError::Malformed(msg.into())
}
