//! Sorvil reading engine: EPUB, MOBI6 and KF8 (AZW3) parsing into a normalized block model.
//! API contract: docs/api.md and docs/superpowers/specs/2026-12-06-sorvil-design.md.
//!
//! Entry points: [`open`] and [`content_hash`]. A [`Book`] exposes metadata, a TOC
//! and *sections* (see [`Section`]); sections are decoded lazily and cached.
//! Parsing never panics on malformed input: every failure is a [`ReaderError`].

#![forbid(unsafe_code)]

mod book;
mod css;
mod detect;
mod epub;
mod error;
mod hash;
mod html;
pub mod limits;
pub mod mobi;
mod model;
mod sectioning;
mod util;

use std::path::Path;

pub use book::Book;
pub use error::ReaderError;
pub use hash::content_hash;
pub use model::{style, Align, Block, Format, Metadata, Section, Span, TocEntry};
pub use sectioning::SECTION_CHAR_LIMIT;

/// Opens an e-book, detecting EPUB (zip with `META-INF/container.xml`) or a
/// `BOOKMOBI` Palm database (MOBI6; KF8 returns [`ReaderError::UnsupportedFormat`]
/// until Task 4b; combo files are read through their MOBI6 part).
pub fn open(path: &Path) -> Result<Book, ReaderError> {
    match detect::detect(path)? {
        detect::Detected::Zip => epub::open(path),
        detect::Detected::Mobi => mobi::open(path),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn book_is_send_sync_internal() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<super::Book>();
    }
}
