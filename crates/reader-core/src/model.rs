//! Normalized document model shared by every format.
//!
//! Conventions (the Flutter reader depends on them):
//! - Text offsets and `char_count` are UTF-16 code units (`encode_utf16().count()`).
//! - `TocEntry::level` starts at 1 for top-level entries (like `h1`).
//! - `Block::ListItem::depth` starts at 0 for a top-level list.
//! - Internal links are `sorvil://section/{index}` or `sorvil://section/{index}#{anchor}`;
//!   the anchor is the raw element id (split at the first `#`). External links
//!   (`http`, `https`, `mailto`) are kept verbatim.

/// Container format of an opened book.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Format {
    Epub,
    Mobi6,
    Kf8,
}

/// Book metadata. Identifiers are raw (the app normalizes ISBNs).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Metadata {
    pub title: String,
    pub authors: Vec<String>,
    pub language: Option<String>,
    pub publisher: Option<String>,
    pub description: Option<String>,
    pub identifiers: Vec<String>,
    /// Subjects / genres (EPUB `dc:subject`, MOBI EXTH 105). Additive field.
    pub subjects: Vec<String>,
}

/// One table-of-contents entry, already mapped to a section index.
///
/// `anchor`, when present, is usually listed in that section's `anchors`; if it is
/// not (broken link in the source book) the reader should go to the section start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TocEntry {
    pub title: String,
    pub level: u8,
    pub section: u32,
    pub anchor: Option<String>,
}

/// A reading unit: one spine item / page-break chunk, or a piece of one when the
/// chapter exceeds [`crate::SECTION_CHAR_LIMIT`] UTF-16 units.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub index: u32,
    pub blocks: Vec<Block>,
    /// `(element id, block index within this section)`.
    pub anchors: Vec<(String, u32)>,
    /// Sum of [`Block::char_count`] over `blocks`.
    pub char_count: u32,
}

/// Horizontal alignment of a paragraph.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum Align {
    #[default]
    Start,
    Center,
    End,
    Justify,
}

/// A block-level element of the normalized document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    Heading {
        level: u8,
        spans: Vec<Span>,
    },
    Paragraph {
        spans: Vec<Span>,
        align: Align,
    },
    Quote {
        spans: Vec<Span>,
    },
    ListItem {
        ordered: bool,
        depth: u8,
        spans: Vec<Span>,
    },
    Pre {
        text: String,
    },
    Image {
        resource_id: String,
        alt: Option<String>,
    },
    Separator,
}

/// A run of text with uniform style and link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    /// Bit set of [`style`] flags.
    pub style: u8,
    pub link: Option<String>,
}

/// Bits of [`Span::style`].
pub mod style {
    pub const BOLD: u8 = 1;
    pub const ITALIC: u8 = 2;
    pub const UNDERLINE: u8 = 4;
    pub const MONO: u8 = 8;
    pub const SUP: u8 = 16;
    pub const SUB: u8 = 32;
}

/// UTF-16 length of a string, saturating at `u32::MAX`.
pub(crate) fn utf16_len(s: &str) -> u32 {
    u32::try_from(s.encode_utf16().count()).unwrap_or(u32::MAX)
}

impl Block {
    /// Spans of a text block (`None` for `Pre`, `Image`, `Separator`).
    pub fn spans(&self) -> Option<&[Span]> {
        match self {
            Block::Heading { spans, .. }
            | Block::Paragraph { spans, .. }
            | Block::Quote { spans }
            | Block::ListItem { spans, .. } => Some(spans),
            Block::Pre { .. } | Block::Image { .. } | Block::Separator => None,
        }
    }

    /// UTF-16 units of the block: span texts or `Pre` text; images and separators count 1.
    pub fn char_count(&self) -> u32 {
        match self {
            Block::Pre { text } => utf16_len(text),
            Block::Image { .. } | Block::Separator => 1,
            other => other
                .spans()
                .unwrap_or(&[])
                .iter()
                .fold(0u32, |acc, s| acc.saturating_add(utf16_len(&s.text))),
        }
    }

    /// Plain text of the block (empty for images and separators).
    pub fn plain_text(&self) -> String {
        match self {
            Block::Pre { text } => text.clone(),
            Block::Image { .. } | Block::Separator => String::new(),
            other => other
                .spans()
                .unwrap_or(&[])
                .iter()
                .map(|s| s.text.as_str())
                .collect(),
        }
    }
}

impl Section {
    /// Plain text of all blocks, one block per line (handy for tests and search).
    pub fn plain_text(&self) -> String {
        let mut out = String::new();
        for (i, b) in self.blocks.iter().enumerate() {
            if i > 0 {
                out.push('\n');
            }
            out.push_str(&b.plain_text());
        }
        out
    }
}
