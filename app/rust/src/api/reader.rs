//! E-book engine surface for the Flutter reader (wraps `reader_core`).
//!
//! Every function here is non-`sync`: flutter_rust_bridge runs it on its worker
//! pool and Dart gets a `Future`, so parsing never blocks the UI isolate.
//! FRB cannot translate types from another crate, so the model is mirrored into
//! flat DTOs (no Dart enums/sealed classes needed on the other side).

use std::path::Path;

use flutter_rust_bridge::frb;
use reader_core::{Align, Block, Book, Format, ReaderError, Section, Span, TocEntry};

/// An opened book. Opaque on the Dart side; call `dispose()` when done.
#[frb(opaque)]
#[derive(Debug)]
pub struct BookHandle {
    book: Book,
}

/// Error thrown to Dart. `code` is stable: `drm`, `unsupported_format`,
/// `malformed`, `not_found`, `too_large`, `io`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReaderErrorDto {
    pub code: String,
    pub message: String,
}

impl From<ReaderError> for ReaderErrorDto {
    fn from(e: ReaderError) -> Self {
        let code = match &e {
            ReaderError::Io(_) => "io",
            ReaderError::UnsupportedFormat => "unsupported_format",
            ReaderError::Drm => "drm",
            ReaderError::Malformed(_) => "malformed",
            ReaderError::NotFound(_) => "not_found",
            ReaderError::TooLarge => "too_large",
        };
        ReaderErrorDto {
            code: code.to_owned(),
            message: e.to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TocEntryDto {
    pub title: String,
    /// 1-based (top level = 1).
    pub level: u8,
    pub section: u32,
    pub anchor: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BookInfoDto {
    /// `epub`, `mobi6` or `kf8`.
    pub format: String,
    pub title: String,
    pub authors: Vec<String>,
    pub language: Option<String>,
    pub publisher: Option<String>,
    pub description: Option<String>,
    /// Raw identifiers (the app extracts ISBNs).
    pub identifiers: Vec<String>,
    pub toc: Vec<TocEntryDto>,
    pub section_count: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpanDto {
    pub text: String,
    /// Bits: 1 bold, 2 italic, 4 underline, 8 mono, 16 sup, 32 sub.
    pub style: u8,
    pub link: Option<String>,
}

const BLOCK_HEADING: u8 = 0;
const BLOCK_PARAGRAPH: u8 = 1;
const BLOCK_QUOTE: u8 = 2;
const BLOCK_LIST_ITEM: u8 = 3;
const BLOCK_PRE: u8 = 4;
const BLOCK_IMAGE: u8 = 5;
const BLOCK_SEPARATOR: u8 = 6;

/// Flat block. `kind`: 0 heading, 1 paragraph, 2 quote, 3 list item, 4 pre,
/// 5 image, 6 separator. `align` (paragraphs): 0 start, 1 center, 2 end, 3 justify.
/// Unused fields are zero / empty.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockDto {
    pub kind: u8,
    pub level: u8,
    pub align: u8,
    pub ordered: bool,
    pub depth: u8,
    pub spans: Vec<SpanDto>,
    /// `Pre` text.
    pub text: String,
    pub resource_id: String,
    pub alt: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnchorDto {
    pub id: String,
    pub block: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SectionDto {
    pub index: u32,
    pub blocks: Vec<BlockDto>,
    pub anchors: Vec<AnchorDto>,
    /// UTF-16 units (= Dart `String.length`); images and separators count 1.
    pub char_count: u32,
}

fn format_name(f: Format) -> &'static str {
    match f {
        Format::Epub => "epub",
        Format::Mobi6 => "mobi6",
        Format::Kf8 => "kf8",
    }
}

fn span_dto(s: &Span) -> SpanDto {
    SpanDto {
        text: s.text.clone(),
        style: s.style,
        link: s.link.clone(),
    }
}

fn spans_dto(spans: &[Span]) -> Vec<SpanDto> {
    spans.iter().map(span_dto).collect()
}

fn align_code(a: Align) -> u8 {
    match a {
        Align::Start => 0,
        Align::Center => 1,
        Align::End => 2,
        Align::Justify => 3,
    }
}

fn empty_block(kind: u8) -> BlockDto {
    BlockDto {
        kind,
        level: 0,
        align: 0,
        ordered: false,
        depth: 0,
        spans: Vec::new(),
        text: String::new(),
        resource_id: String::new(),
        alt: None,
    }
}

fn block_dto(b: &Block) -> BlockDto {
    match b {
        Block::Heading { level, spans } => BlockDto {
            level: *level,
            spans: spans_dto(spans),
            ..empty_block(BLOCK_HEADING)
        },
        Block::Paragraph { spans, align } => BlockDto {
            align: align_code(*align),
            spans: spans_dto(spans),
            ..empty_block(BLOCK_PARAGRAPH)
        },
        Block::Quote { spans } => BlockDto {
            spans: spans_dto(spans),
            ..empty_block(BLOCK_QUOTE)
        },
        Block::ListItem {
            ordered,
            depth,
            spans,
        } => BlockDto {
            ordered: *ordered,
            depth: *depth,
            spans: spans_dto(spans),
            ..empty_block(BLOCK_LIST_ITEM)
        },
        Block::Pre { text } => BlockDto {
            text: text.clone(),
            ..empty_block(BLOCK_PRE)
        },
        Block::Image { resource_id, alt } => BlockDto {
            resource_id: resource_id.clone(),
            alt: alt.clone(),
            ..empty_block(BLOCK_IMAGE)
        },
        Block::Separator => empty_block(BLOCK_SEPARATOR),
    }
}

fn section_dto(s: &Section) -> SectionDto {
    SectionDto {
        index: s.index,
        blocks: s.blocks.iter().map(block_dto).collect(),
        anchors: s
            .anchors
            .iter()
            .map(|(id, block)| AnchorDto {
                id: id.clone(),
                block: *block,
            })
            .collect(),
        char_count: s.char_count,
    }
}

fn toc_dto(e: &TocEntry) -> TocEntryDto {
    TocEntryDto {
        title: e.title.clone(),
        level: e.level,
        section: e.section,
        anchor: e.anchor.clone(),
    }
}

/// Opens an EPUB / MOBI / AZW3 file (format detected from the content).
pub fn open_book(path: String) -> Result<BookHandle, ReaderErrorDto> {
    let book = reader_core::open(Path::new(&path))?;
    Ok(BookHandle { book })
}

/// Metadata, TOC and section count.
pub fn book_info(handle: &BookHandle) -> BookInfoDto {
    let b = &handle.book;
    let m = b.metadata();
    BookInfoDto {
        format: format_name(b.format()).to_owned(),
        title: m.title.clone(),
        authors: m.authors.clone(),
        language: m.language.clone(),
        publisher: m.publisher.clone(),
        description: m.description.clone(),
        identifiers: m.identifiers.clone(),
        toc: b.toc().iter().map(toc_dto).collect(),
        section_count: b.section_count(),
    }
}

/// One section's blocks (decoded lazily and cached by the engine).
pub fn load_section(handle: &BookHandle, index: u32) -> Result<SectionDto, ReaderErrorDto> {
    Ok(section_dto(&handle.book.section(index)?))
}

/// Resource bytes (images) by `resource_id`.
pub fn load_resource(handle: &BookHandle, id: String) -> Result<Vec<u8>, ReaderErrorDto> {
    Ok(handle.book.resource(&id)?)
}

/// Cover image bytes, when the book declares one.
pub fn book_cover(handle: &BookHandle) -> Option<Vec<u8>> {
    handle.book.cover()
}

/// UTF-16 char count of every section (global progress).
pub fn section_char_counts(handle: &BookHandle) -> Result<Vec<u32>, ReaderErrorDto> {
    Ok(handle.book.section_char_counts()?)
}

/// SHA-256 hex of the file (streaming).
pub fn content_hash(path: String) -> Result<String, ReaderErrorDto> {
    Ok(reader_core::content_hash(Path::new(&path))?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_codes_are_stable() {
        let cases = [
            (ReaderError::Io("x".into()), "io"),
            (ReaderError::UnsupportedFormat, "unsupported_format"),
            (ReaderError::Drm, "drm"),
            (ReaderError::Malformed("x".into()), "malformed"),
            (ReaderError::NotFound("x".into()), "not_found"),
            (ReaderError::TooLarge, "too_large"),
        ];
        for (e, code) in cases {
            assert_eq!(ReaderErrorDto::from(e).code, code);
        }
    }

    #[test]
    fn block_dto_is_flat() {
        let b = Block::ListItem {
            ordered: true,
            depth: 2,
            spans: vec![Span {
                text: "a\u{1F600}".into(),
                style: 3,
                link: Some("sorvil://section/1#x".into()),
            }],
        };
        let d = block_dto(&b);
        assert_eq!(d.kind, BLOCK_LIST_ITEM);
        assert!(d.ordered);
        assert_eq!(d.depth, 2);
        assert_eq!(d.spans[0].style, 3);
        assert_eq!(d.spans[0].link.as_deref(), Some("sorvil://section/1#x"));
        let img = block_dto(&Block::Image {
            resource_id: "OEBPS/a.png".into(),
            alt: None,
        });
        assert_eq!(img.kind, BLOCK_IMAGE);
        assert_eq!(img.resource_id, "OEBPS/a.png");
        assert_eq!(block_dto(&Block::Separator).kind, BLOCK_SEPARATOR);
        let p = block_dto(&Block::Paragraph {
            spans: vec![],
            align: Align::Center,
        });
        assert_eq!((p.kind, p.align), (BLOCK_PARAGRAPH, 1));
    }

    #[test]
    fn missing_file_is_io_error() {
        let err = open_book("/nonexistent/sorvil/book.epub".into()).unwrap_err();
        assert_eq!(err.code, "io");
        assert_eq!(
            content_hash("/nonexistent/sorvil/book.epub".into())
                .unwrap_err()
                .code,
            "io"
        );
    }

    /// Opens the real sample books through the bridge functions and checks the DTO
    /// conversion. Run with `cargo test -- --ignored` (needs `.samples/`).
    #[test]
    #[ignore]
    fn opens_samples() {
        let dir = std::env::var("SORVIL_SAMPLES")
            .unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../.samples").to_owned());
        let dir = Path::new(&dir);
        let mut opened = std::collections::BTreeMap::<String, usize>::new();
        let mut files = Vec::new();
        for sub in ["gutenberg", "calibre"] {
            if let Ok(rd) = std::fs::read_dir(dir.join(sub)) {
                files.extend(rd.flatten().map(|e| e.path()));
            }
        }
        files.sort();
        assert!(!files.is_empty(), "no samples under {}", dir.display());
        for f in files {
            let path = f.to_string_lossy().into_owned();
            let hash = content_hash(path.clone()).expect("hash");
            assert_eq!(hash.len(), 64);
            let handle = match open_book(path.clone()) {
                Ok(h) => h,
                Err(e) => {
                    // KF8 may be unsupported until Task 4b lands; everything else must open.
                    assert_eq!(e.code, "unsupported_format", "{path}: {e:?}");
                    println!("{path}: {} (expected for KF8 before Task 4b)", e.code);
                    continue;
                }
            };
            let info = book_info(&handle);
            assert!(!info.title.is_empty(), "{path}: empty title");
            assert!(info.section_count > 0);
            let counts = section_char_counts(&handle).expect("counts");
            assert_eq!(counts.len(), info.section_count as usize);
            for t in &info.toc {
                assert!(t.level >= 1 && t.section < info.section_count, "{path}: {t:?}");
            }
            let mut images = 0;
            for i in 0..info.section_count {
                let s = load_section(&handle, i).expect("section");
                assert_eq!(s.index, i);
                let sum: u32 = s
                    .blocks
                    .iter()
                    .map(|b| match b.kind {
                        BLOCK_PRE => b.text.encode_utf16().count() as u32,
                        BLOCK_IMAGE | BLOCK_SEPARATOR => 1,
                        _ => b.spans.iter().map(|s| s.text.encode_utf16().count() as u32).sum(),
                    })
                    .sum();
                assert_eq!(sum, s.char_count, "{path} §{i}: DTO char count");
                assert_eq!(s.char_count, counts[i as usize], "{path} §{i}");
                for a in &s.anchors {
                    assert!((a.block as usize) <= s.blocks.len());
                }
                for b in &s.blocks {
                    assert!(b.kind <= BLOCK_SEPARATOR);
                    if b.kind == BLOCK_IMAGE && images < 3 {
                        let bytes = load_resource(&handle, b.resource_id.clone()).expect("image");
                        assert!(!bytes.is_empty());
                        images += 1;
                    }
                }
            }
            let _ = book_cover(&handle);
            println!(
                "{path}: {} \"{}\" {} sections, {} toc, {} chars",
                info.format,
                info.title,
                info.section_count,
                info.toc.len(),
                counts.iter().map(|&c| u64::from(c)).sum::<u64>()
            );
            *opened.entry(info.format).or_default() += 1;
        }
        assert!(opened.get("epub").copied().unwrap_or(0) >= 1, "{opened:?}");
        assert!(opened.get("mobi6").copied().unwrap_or(0) >= 1, "{opened:?}");
    }
}
