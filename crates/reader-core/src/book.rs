//! Format-independent book: section planning, TOC mapping and the section cache.
//!
//! Every format implements [`Source`] (a list of *chapters*, each normalizing to
//! blocks). At open time the [`Plan`] decides how many sections each chapter yields:
//! a chapter whose raw size already bounds its text under the limit is a single
//! section without being parsed; larger chapters are parsed once to compute their
//! exact split. Sections are then produced lazily and cached (LRU of 8).

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};

use crate::html::Chapter;
use crate::model::{Block, Format, Metadata, Section, TocEntry};
use crate::sectioning::{fit_parts, split_chapter, Part, SECTION_CHAR_LIMIT};
use crate::util::{collapse_ws, to_u32};
use crate::ReaderError;

const CACHE_CAPACITY: usize = 8;

/// Maps a chapter (+ optional anchor) to its final section index.
pub(crate) trait SectionLookup {
    fn section_of(&self, chapter: usize, anchor: Option<&str>) -> Option<u32>;
}

/// Lookup used while planning: section indices are not known yet, so internal
/// links resolve to nothing (they do not influence block or char counts).
pub(crate) struct NoTargets;

impl SectionLookup for NoTargets {
    fn section_of(&self, _chapter: usize, _anchor: Option<&str>) -> Option<u32> {
        None
    }
}

/// Builds the `sorvil://` link for a chapter/anchor target.
pub(crate) fn internal_link(
    lookup: &dyn SectionLookup,
    chapter: usize,
    anchor: Option<&str>,
) -> Option<String> {
    let anchor = anchor.filter(|a| !a.is_empty());
    let section = lookup.section_of(chapter, anchor)?;
    Some(match anchor {
        Some(a) => format!("sorvil://section/{section}#{a}"),
        None => format!("sorvil://section/{section}"),
    })
}

/// A format backend: an ordered list of chapters plus resources.
///
/// Implemented by EPUB (spine items), MOBI6 (page-break chunks) and KF8
/// (reassembled XHTML files); each calls [`Book::build`].
pub(crate) trait Source: Send + Sync {
    fn chapter_count(&self) -> usize;
    /// Upper bound of the chapter's text length in UTF-16 units (e.g. its raw byte
    /// length, since markup only shrinks), or `None` if unknown.
    fn chapter_size_bound(&self, chapter: usize) -> Option<u64>;
    /// Parses and normalizes one chapter; links are resolved through `lookup`.
    fn load_chapter(
        &self,
        chapter: usize,
        lookup: &dyn SectionLookup,
    ) -> Result<Chapter, ReaderError>;
    fn resource(&self, id: &str) -> Result<Vec<u8>, ReaderError>;
    fn cover(&self) -> Option<Vec<u8>>;
}

/// TOC entry before section mapping.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RawTocEntry {
    pub title: String,
    pub level: u8,
    pub chapter: usize,
    pub anchor: Option<String>,
}

#[derive(Debug, Clone)]
struct ChapterPlan {
    first_section: u32,
    parts: usize,
    /// Part index of every anchor (only for multi-part chapters).
    anchor_parts: HashMap<String, u32>,
}

/// Char counts per chapter, known so far (one entry per part).
type KnownCounts = Vec<Option<Vec<u32>>>;

/// How chapters map to sections.
#[derive(Debug, Clone)]
pub(crate) struct Plan {
    chapters: Vec<ChapterPlan>,
    /// `(chapter, part)` of every section.
    sections: Vec<(usize, usize)>,
}

impl SectionLookup for Plan {
    fn section_of(&self, chapter: usize, anchor: Option<&str>) -> Option<u32> {
        let cp = self.chapters.get(chapter)?;
        let part = anchor
            .and_then(|a| cp.anchor_parts.get(a))
            .copied()
            .unwrap_or(0);
        Some(cp.first_section.saturating_add(part))
    }
}

fn tolerable(e: &ReaderError) -> bool {
    matches!(e, ReaderError::NotFound(_) | ReaderError::Malformed(_))
}

impl Plan {
    /// Returns the plan and the char counts already known per chapter.
    fn compute(source: &dyn Source) -> Result<(Plan, KnownCounts), ReaderError> {
        let n = source.chapter_count();
        let mut chapters = Vec::with_capacity(n);
        let mut sections = Vec::new();
        let mut counts = Vec::with_capacity(n);
        for ch in 0..n {
            let first_section = to_u32(sections.len());
            let small = source
                .chapter_size_bound(ch)
                .is_some_and(|b| b <= u64::from(SECTION_CHAR_LIMIT));
            let (parts, anchor_parts, known) = if small {
                (1, HashMap::new(), None)
            } else {
                match source.load_chapter(ch, &NoTargets) {
                    Ok(chapter) => {
                        let parts = split_chapter(chapter, SECTION_CHAR_LIMIT);
                        let mut map = HashMap::new();
                        if parts.len() > 1 {
                            for (pi, p) in parts.iter().enumerate() {
                                for (id, _) in &p.anchors {
                                    map.entry(id.clone()).or_insert(to_u32(pi));
                                }
                            }
                        }
                        let known: Vec<u32> = parts.iter().map(|p| p.char_count).collect();
                        (parts.len(), map, Some(known))
                    }
                    Err(e) if tolerable(&e) => (1, HashMap::new(), None),
                    Err(e) => return Err(e),
                }
            };
            for part in 0..parts {
                sections.push((ch, part));
            }
            chapters.push(ChapterPlan {
                first_section,
                parts,
                anchor_parts,
            });
            counts.push(known);
        }
        Ok((Plan { chapters, sections }, counts))
    }

    fn map_toc(&self, raw: Vec<RawTocEntry>) -> Vec<TocEntry> {
        raw.into_iter()
            .filter_map(|e| {
                let title = collapse_ws(&e.title);
                if title.is_empty() {
                    return None;
                }
                let section = self.section_of(e.chapter, e.anchor.as_deref())?;
                Some(TocEntry {
                    title,
                    level: e.level.max(1),
                    section,
                    anchor: e.anchor.filter(|a| !a.is_empty()),
                })
            })
            .collect()
    }
}

/// Small LRU of sections (most recently used at the end).
struct Lru {
    items: Vec<Section>,
}

impl Lru {
    fn get(&mut self, index: u32) -> Option<Section> {
        let pos = self.items.iter().position(|s| s.index == index)?;
        let s = self.items.remove(pos);
        let out = s.clone();
        self.items.push(s);
        Some(out)
    }

    fn put(&mut self, section: Section) {
        self.items.retain(|s| s.index != section.index);
        self.items.push(section);
        while self.items.len() > CACHE_CAPACITY {
            self.items.remove(0);
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// An opened e-book. `Send + Sync`; all methods take `&self`.
pub struct Book {
    format: Format,
    metadata: Metadata,
    toc: Vec<TocEntry>,
    plan: Plan,
    source: Box<dyn Source>,
    cache: Mutex<Lru>,
    counts: Mutex<KnownCounts>,
}

impl std::fmt::Debug for Book {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Book")
            .field("format", &self.format)
            .field("title", &self.metadata.title)
            .field("sections", &self.plan.sections.len())
            .finish()
    }
}

impl Book {
    /// Assembles a book from a format backend: computes the section plan, maps the
    /// TOC (falling back to h1/h2 headings when it is empty).
    pub(crate) fn build(
        format: Format,
        metadata: Metadata,
        source: Box<dyn Source>,
        raw_toc: Vec<RawTocEntry>,
    ) -> Result<Book, ReaderError> {
        let (plan, counts) = Plan::compute(source.as_ref())?;
        if plan.sections.is_empty() {
            return Err(ReaderError::Malformed("book has no content".into()));
        }
        let mut toc = plan.map_toc(raw_toc);
        if toc.is_empty() {
            toc = heading_toc(&plan, source.as_ref());
        }
        Ok(Book {
            format,
            metadata,
            toc,
            plan,
            source,
            cache: Mutex::new(Lru { items: Vec::new() }),
            counts: Mutex::new(counts),
        })
    }

    pub fn format(&self) -> Format {
        self.format
    }

    pub fn metadata(&self) -> &Metadata {
        &self.metadata
    }

    pub fn toc(&self) -> &[TocEntry] {
        &self.toc
    }

    pub fn section_count(&self) -> u32 {
        to_u32(self.plan.sections.len())
    }

    /// Loads one section (cached).
    pub fn section(&self, index: u32) -> Result<Section, ReaderError> {
        if let Some(s) = lock(&self.cache).get(index) {
            return Ok(s);
        }
        let &(chapter, part) = self
            .plan
            .sections
            .get(index as usize)
            .ok_or_else(|| ReaderError::NotFound(format!("section {index}")))?;
        let cp = self
            .plan
            .chapters
            .get(chapter)
            .ok_or_else(|| ReaderError::NotFound(format!("section {index}")))?;
        let parts = self.load_parts(chapter, cp.parts, &self.plan)?;
        let first = cp.first_section;
        let lo = part.saturating_sub(2);
        let hi = part.saturating_add(5);
        let mut wanted = None;
        let mut cache = lock(&self.cache);
        for (pi, p) in parts.into_iter().enumerate() {
            let section = Section {
                index: first.saturating_add(to_u32(pi)),
                blocks: p.blocks,
                anchors: p.anchors,
                char_count: p.char_count,
            };
            if pi == part {
                wanted = Some(section.clone());
            }
            if (lo..=hi).contains(&pi) {
                cache.put(section);
            }
        }
        wanted.ok_or_else(|| ReaderError::NotFound(format!("section {index}")))
    }

    fn load_parts(
        &self,
        chapter: usize,
        planned: usize,
        lookup: &dyn SectionLookup,
    ) -> Result<Vec<Part>, ReaderError> {
        let ch = self.source.load_chapter(chapter, lookup)?;
        let mut parts = split_chapter(ch, SECTION_CHAR_LIMIT);
        fit_parts(&mut parts, planned);
        if let Some(slot) = lock(&self.counts).get_mut(chapter) {
            if slot.is_none() {
                *slot = Some(parts.iter().map(|p| p.char_count).collect());
            }
        }
        Ok(parts)
    }

    /// Image (or other resource) bytes by `resource_id`.
    pub fn resource(&self, id: &str) -> Result<Vec<u8>, ReaderError> {
        self.source.resource(id)
    }

    pub fn cover(&self) -> Option<Vec<u8>> {
        self.source.cover()
    }

    /// UTF-16 char count of every section (parses chapters not measured yet).
    pub fn section_char_counts(&self) -> Result<Vec<u32>, ReaderError> {
        let missing: Vec<usize> = lock(&self.counts)
            .iter()
            .enumerate()
            .filter(|(_, c)| c.is_none())
            .map(|(i, _)| i)
            .collect();
        for chapter in missing {
            let planned = self.plan.chapters.get(chapter).map_or(1, |c| c.parts);
            self.load_parts(chapter, planned, &NoTargets)?;
        }
        let counts = lock(&self.counts);
        let mut out = Vec::with_capacity(self.plan.sections.len());
        for (chapter, cp) in self.plan.chapters.iter().enumerate() {
            let known = counts.get(chapter).and_then(|c| c.as_ref());
            for part in 0..cp.parts {
                out.push(known.and_then(|k| k.get(part)).copied().unwrap_or(0));
            }
        }
        Ok(out)
    }
}

/// Fallback TOC: h1/h2 headings of every section.
fn heading_toc(plan: &Plan, source: &dyn Source) -> Vec<TocEntry> {
    let mut toc = Vec::new();
    for (chapter, cp) in plan.chapters.iter().enumerate() {
        let Ok(ch) = source.load_chapter(chapter, &NoTargets) else {
            continue;
        };
        let mut parts = split_chapter(ch, SECTION_CHAR_LIMIT);
        fit_parts(&mut parts, cp.parts);
        for (pi, part) in parts.iter().enumerate() {
            for block in &part.blocks {
                if let Block::Heading { level, .. } = block {
                    if *level <= 2 {
                        let title = collapse_ws(&block.plain_text());
                        if !title.is_empty() {
                            toc.push(TocEntry {
                                title,
                                level: *level,
                                section: cp.first_section.saturating_add(to_u32(pi)),
                                anchor: None,
                            });
                        }
                    }
                }
            }
        }
    }
    toc
}
