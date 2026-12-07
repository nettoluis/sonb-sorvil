//! Fixture generators for the integration tests (EPUB zip writer, MOBI6 PDB
//! writer with PalmDOC compression, trailing entries, EXTH...).
#![allow(dead_code)]

pub mod epub;
pub mod kf8;
pub mod mobi;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use reader_core::{Block, Book, Section, Span};

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// The workspace root (two levels above this crate).
pub fn workspace_root() -> PathBuf {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    manifest
        .ancestors()
        .nth(2)
        .unwrap_or(manifest)
        .to_path_buf()
}

/// A `SORVIL_SAMPLE_BOOKS` value as a path: relative paths are taken from the
/// workspace root (where the documented command runs), not from this crate's
/// directory (cargo's working directory for tests).
pub fn resolve_sample_dir(value: &str) -> PathBuf {
    let path = Path::new(value);
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        workspace_root().join(path)
    }
}

/// The real-books directory from `SORVIL_SAMPLE_BOOKS`, if set.
pub fn sample_books_dir() -> Option<PathBuf> {
    std::env::var("SORVIL_SAMPLE_BOOKS")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .map(|v| resolve_sample_dir(&v))
}

/// Writes `bytes` to a unique temp file and returns its path.
pub fn write_temp(name: &str, bytes: &[u8]) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("reader-core-fixtures");
    std::fs::create_dir_all(&dir).expect("create fixture dir");
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let path = dir.join(format!("{}-{}-{name}", std::process::id(), n));
    std::fs::write(&path, bytes).expect("write fixture");
    path
}

/// Every section of the book.
pub fn sections(book: &Book) -> Vec<Section> {
    (0..book.section_count())
        .map(|i| book.section(i).expect("section"))
        .collect()
}

/// Plain text of every section, joined.
pub fn book_text(book: &Book) -> String {
    sections(book)
        .iter()
        .map(Section::plain_text)
        .collect::<Vec<_>>()
        .join("\n")
}

/// All spans of all text blocks of a section.
pub fn spans(section: &Section) -> Vec<Span> {
    section
        .blocks
        .iter()
        .filter_map(Block::spans)
        .flat_map(|s| s.iter().cloned())
        .collect()
}

/// Deterministic xorshift PRNG for corruption tests.
pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    pub fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            (self.next() % n as u64) as usize
        }
    }
}
