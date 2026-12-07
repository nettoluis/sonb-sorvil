use std::fs::File;
use std::io::{ErrorKind, Read};
use std::path::Path;

use crate::ReaderError;

/// Container detected from the first bytes of a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Detected {
    /// A zip archive (EPUB is confirmed later via `META-INF/container.xml`).
    Zip,
    /// A Palm database of type/creator `BOOKMOBI` (MOBI6, KF8 or combo).
    Mobi,
}

pub(crate) fn detect(path: &Path) -> Result<Detected, ReaderError> {
    let mut file = File::open(path)?;
    let mut head = [0u8; 68];
    let mut filled = 0;
    while filled < head.len() {
        match file.read(head.get_mut(filled..).unwrap_or(&mut [])) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.into()),
        }
    }
    detect_bytes(head.get(..filled).unwrap_or(&[]))
}

pub(crate) fn detect_bytes(head: &[u8]) -> Result<Detected, ReaderError> {
    if head.starts_with(b"PK\x03\x04") {
        return Ok(Detected::Zip);
    }
    if head.get(60..68) == Some(b"BOOKMOBI".as_slice()) {
        return Ok(Detected::Mobi);
    }
    Err(ReaderError::UnsupportedFormat)
}
