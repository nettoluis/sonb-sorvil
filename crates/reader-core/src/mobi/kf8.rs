//! KF8 (AZW3), standalone or as the second half of a MOBI6+KF8 combo file.
//!
//! Pipeline at open time:
//! 1. Decompress the KF8 text records (PalmDOC / HUFF-CDIC, trailing entries
//!    stripped) — header fields and record indices come from the KF8 record 0,
//!    which for a combo file is record `EXTH 121` (indices relative to it).
//! 2. Split the text into flows with the FDST table: flow 0 is the XHTML,
//!    the rest are CSS / SVG resources (`kindle:flow:N`).
//! 3. Rebuild every XHTML file from the SKEL and FRAG indices ([`skeleton`]).
//! 4. Collect every link target (`kindle:pos:fid:F:off:O` in the markup and the
//!    NCX entries), convert it to a virtual text position
//!    (`FRAG[F].insert_pos + O`), find the file that contains it and insert an
//!    empty `<a id="kf8pos{pos}"></a>` marker there (never inside a tag, never
//!    before `<body>`), so links resolve to `sorvil://section/{i}#kf8pos{pos}`.
//! 5. Each rebuilt file is one chapter (split into sections by the usual rules);
//!    the TOC comes from the NCX index (CNCX labels, parent hierarchy).
//!
//! Images are `kindle:embed:XXXX` → record `first_image_index + n - 1` →
//! resource id `rec:{absolute index}`; for combo files the first image index is
//! the MOBI6 header's, because the images are stored once, before the boundary.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use crate::book::{internal_link, Book, RawTocEntry, SectionLookup, Source};
use crate::css::{Stylesheet, MAX_CSS_BYTES};
use crate::error::malformed;
use crate::html::{normalize, Attrs, Chapter, Resolver};
use crate::mobi::headers::Record0;
use crate::mobi::indx::{read_index, Index, NULL_INDEX};
use crate::mobi::skeleton::{self, AssembledFile, ANGLE_SCAN_LIMIT};
use crate::mobi::{fdst, kindle_links, MobiFile, TextEncoding};
use crate::model::Format;
use crate::util::{external_link, find_ci, percent_decode};
use crate::ReaderError;

/// Absolute offsets of the KF8 index fields in the KF8 record 0.
pub(crate) mod offsets {
    pub const FDST: usize = 0xC0;
    pub const NCX: usize = 0xF4;
    pub const FRAG: usize = 0xF8;
    pub const SKEL: usize = 0xFC;
}

/// Maximum nesting depth of TOC entries.
const MAX_TOC_LEVEL: u8 = 16;

/// An index field of a KF8 header; `None` if NULL or outside the declared header.
pub(crate) fn header_index(header: &Record0, offset: usize) -> Option<usize> {
    let end = 16usize.saturating_add(header.mobi.header_length as usize);
    if offset.saturating_add(4) > end {
        return None;
    }
    header
        .u32_at(offset)
        .filter(|&v| v != NULL_INDEX)
        .map(|v| v as usize)
}

/// True if the header declares a SKEL index, i.e. it is a real KF8 header.
pub(crate) fn has_kf8_indices(header: &Record0) -> bool {
    header_index(header, offsets::SKEL).is_some()
}

/// Anchor id of the marker inserted at virtual position `pos`.
fn marker_id(pos: u64) -> String {
    format!("kf8pos{pos}")
}

/// Virtual position → (file, marker id).
type Targets = HashMap<u64, (usize, String)>;

pub(crate) struct Kf8Source {
    file: Arc<MobiFile>,
    /// Rebuilt XHTML files (with target markers), one chapter each.
    files: Vec<Vec<u8>>,
    /// FDST flows (flow 0, the XHTML, is left empty).
    flows: Vec<Vec<u8>>,
    /// Insert position of every FRAG entry (`fid` → virtual position).
    frag_insert: Vec<usize>,
    targets: Targets,
    /// Parsed CSS flows.
    css: Mutex<HashMap<usize, Option<Arc<Stylesheet>>>>,
}

impl Kf8Source {
    /// Virtual position of `kindle:pos:fid:F:off:O`.
    fn pos_of(&self, fid: u64, off: u64) -> Option<u64> {
        let insert = *self.frag_insert.get(usize::try_from(fid).ok()?)?;
        (insert as u64).checked_add(off)
    }

    fn flow_stylesheet(&self, n: usize) -> Option<Arc<Stylesheet>> {
        let mut cache = self.css.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(cached) = cache.get(&n) {
            return cached.clone();
        }
        let sheet = self
            .flows
            .get(n)
            .filter(|f| !f.is_empty() && f.len() <= MAX_CSS_BYTES)
            .map(|f| Arc::new(Stylesheet::parse(&self.file.decode(f))));
        cache.insert(n, sheet.clone());
        sheet
    }

    /// Resource id for an image URL (`kindle:embed`, or an SVG flow wrapping one).
    fn image_id(&self, url: &str) -> Option<String> {
        let n = kindle_links::parse_embed(url).or_else(|| {
            let flow = self.flows.get(kindle_links::parse_flow(url)?)?;
            kindle_links::first_embed(flow)
        })?;
        let index = self.file.image_record_index(n)?;
        Some(format!("rec:{index}"))
    }
}

struct Kf8Resolver<'a> {
    src: &'a Kf8Source,
    chapter: usize,
    lookup: &'a dyn SectionLookup,
}

impl Resolver for Kf8Resolver<'_> {
    fn link(&self, attrs: &Attrs) -> Option<String> {
        let href = attrs.get("href")?.trim();
        if let Some((fid, off)) = kindle_links::parse_pos(href) {
            let pos = self.src.pos_of(fid, off)?;
            let (file, anchor) = self.src.targets.get(&pos)?;
            return internal_link(self.lookup, *file, Some(anchor));
        }
        if let Some(fragment) = href.strip_prefix('#') {
            return internal_link(self.lookup, self.chapter, Some(&percent_decode(fragment)));
        }
        external_link(href).flatten()
    }

    fn image(&self, attrs: &Attrs) -> Option<String> {
        let url = attrs
            .get("src")
            .or_else(|| attrs.get("xlink:href"))
            .or_else(|| attrs.get("href"))?;
        self.src.image_id(url)
    }

    fn stylesheet(&self, href: &str) -> Option<Arc<Stylesheet>> {
        self.src.flow_stylesheet(kindle_links::parse_flow(href)?)
    }
}

impl Source for Kf8Source {
    fn chapter_count(&self) -> usize {
        self.files.len()
    }

    fn chapter_size_bound(&self, chapter: usize) -> Option<u64> {
        self.files.get(chapter).map(|f| f.len() as u64)
    }

    fn load_chapter(
        &self,
        chapter: usize,
        lookup: &dyn SectionLookup,
    ) -> Result<Chapter, ReaderError> {
        let data = self
            .files
            .get(chapter)
            .ok_or_else(|| ReaderError::NotFound(format!("chapter {chapter}")))?;
        let html = self.file.decode(data);
        let resolver = Kf8Resolver {
            src: self,
            chapter,
            lookup,
        };
        Ok(normalize(&html, &resolver))
    }

    fn resource(&self, id: &str) -> Result<Vec<u8>, ReaderError> {
        let index = id
            .strip_prefix("rec:")
            .and_then(|n| n.parse::<usize>().ok())
            .ok_or_else(|| ReaderError::NotFound(id.to_string()))?;
        self.file.image(index)
    }

    fn cover(&self) -> Option<Vec<u8>> {
        self.file.cover()
    }
}

/// Position just after the `<body …>` start tag (0 if there is none).
fn body_start(data: &[u8]) -> usize {
    let Some(i) = find_ci(data, b"<body", 0) else {
        return 0;
    };
    data.get(i..)
        .and_then(|t| t.iter().position(|&b| b == b'>'))
        .map_or(data.len(), |j| i + j + 1)
}

/// Safe marker position for offset `at`: not before `<body>`, not inside a tag
/// (moved past its `>`), not inside a UTF-8 sequence.
fn insertion_point(data: &[u8], body_end: usize, at: usize, utf8: bool) -> usize {
    let mut p = at.min(data.len()).max(body_end.min(data.len()));
    let before = data
        .get(p.saturating_sub(ANGLE_SCAN_LIMIT)..p)
        .unwrap_or_default();
    if let Some(i) = before.iter().rposition(|&b| b == b'<' || b == b'>') {
        if before.get(i) == Some(&b'<') {
            p = data
                .get(p..)
                .and_then(|t| t.iter().take(ANGLE_SCAN_LIMIT).position(|&b| b == b'>'))
                .map_or(p, |j| p + j + 1);
        }
    }
    if utf8 {
        while data.get(p).is_some_and(|b| b & 0xC0 == 0x80) {
            p += 1;
        }
    }
    p
}

/// `(file, offset in file)` of a virtual position. `order` sorts files by start.
fn locate(files: &[AssembledFile], order: &[usize], pos: u64) -> Option<(usize, usize)> {
    let pos = usize::try_from(pos).ok()?;
    let k = order.partition_point(|&i| files.get(i).is_some_and(|f| f.start <= pos));
    let &i = order.get(k.checked_sub(1)?)?;
    let f = files.get(i)?;
    (pos < f.end()).then(|| (i, pos - f.start))
}

/// Inserts a marker at every target position; returns the marked files and the
/// position → (file, marker id) map.
fn mark_targets(
    files: Vec<AssembledFile>,
    positions: &[u64],
    utf8: bool,
) -> (Vec<Vec<u8>>, Targets) {
    let mut order: Vec<usize> = (0..files.len()).collect();
    order.sort_by_key(|&i| files.get(i).map_or(0, |f| f.start));
    let mut per_file: Vec<Vec<(usize, u64)>> = vec![Vec::new(); files.len()];
    let mut targets = HashMap::new();
    for &pos in positions {
        if targets.contains_key(&pos) {
            continue;
        }
        if let Some((fi, off)) = locate(&files, &order, pos) {
            if let Some(list) = per_file.get_mut(fi) {
                list.push((off, pos));
                targets.insert(pos, (fi, marker_id(pos)));
            }
        }
    }
    let marked = files
        .into_iter()
        .zip(per_file)
        .map(|(f, wanted)| {
            if wanted.is_empty() {
                return f.data;
            }
            let body_end = body_start(&f.data);
            let mut points: Vec<(usize, u64)> = wanted
                .iter()
                .map(|&(off, pos)| (insertion_point(&f.data, body_end, off, utf8), pos))
                .collect();
            points.sort_unstable();
            let mut out = Vec::with_capacity(f.data.len() + points.len() * 32);
            let mut copied = 0usize;
            for (at, pos) in points {
                out.extend_from_slice(f.data.get(copied..at).unwrap_or_default());
                copied = at.max(copied);
                out.extend_from_slice(format!("<a id=\"{}\"></a>", marker_id(pos)).as_bytes());
            }
            out.extend_from_slice(f.data.get(copied..).unwrap_or_default());
            out
        })
        .collect();
    (marked, targets)
}

/// An NCX entry before mapping to chapters.
#[derive(Debug, Clone)]
struct NcxEntry {
    title: String,
    level: u8,
    pos: u64,
}

/// NCX entries in reading (depth-first) order. Tags: 1 = position, 3 = label
/// (CNCX), 4 = heading level, 6 = (fid, offset), 21 = parent.
fn ncx_entries(
    index: &Index,
    frag_insert: &[usize],
    decode: &dyn Fn(&[u8]) -> String,
) -> Vec<NcxEntry> {
    let n = index.entries.len();
    let mut items: Vec<Option<NcxEntry>> = Vec::with_capacity(n);
    let mut parents: Vec<Option<usize>> = Vec::with_capacity(n);
    for (i, e) in index.entries.iter().enumerate() {
        let title = e
            .value(3, 0)
            .and_then(|o| index.cncx_bytes(o))
            .map(decode)
            .unwrap_or_default();
        let pos = match (e.value(6, 0), e.value(6, 1)) {
            (Some(fid), Some(off)) => usize::try_from(fid)
                .ok()
                .and_then(|f| frag_insert.get(f))
                .and_then(|&ins| (ins as u64).checked_add(off)),
            _ => e.value(1, 0),
        };
        let level = e
            .value(4, 0)
            .and_then(|l| u8::try_from(l.saturating_add(1)).ok())
            .unwrap_or(1)
            .clamp(1, MAX_TOC_LEVEL);
        items.push(pos.map(|pos| NcxEntry { title, level, pos }));
        parents.push(
            e.value(21, 0)
                .and_then(|p| usize::try_from(p).ok())
                .filter(|&p| p < n && p != i),
        );
    }
    if parents.iter().all(Option::is_none) {
        return items.into_iter().flatten().collect();
    }
    // Rebuild the tree from parent links; children keep index order.
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut roots = Vec::new();
    for (i, p) in parents.iter().enumerate() {
        match p.and_then(|p| children.get_mut(p)) {
            Some(list) => list.push(i),
            None => roots.push(i),
        }
    }
    let mut out = Vec::with_capacity(n);
    let mut visited = vec![false; n];
    let mut stack: Vec<(usize, u8)> = roots.iter().rev().map(|&r| (r, 1)).collect();
    while let Some((i, depth)) = stack.pop() {
        if visited.get(i).copied().unwrap_or(true) {
            continue;
        }
        if let Some(v) = visited.get_mut(i) {
            *v = true;
        }
        if let Some(Some(item)) = items.get(i) {
            let mut item = item.clone();
            item.level = depth;
            out.push(item);
        }
        if let Some(kids) = children.get(i) {
            let next = depth.saturating_add(1).min(MAX_TOC_LEVEL);
            stack.extend(kids.iter().rev().map(|&k| (k, next)));
        }
    }
    out
}

/// Builds the book from a KF8 header whose record indices are relative to `base`.
fn build(
    file: Arc<MobiFile>,
    header: Record0,
    base: usize,
    fallback_title: &str,
) -> Result<Book, ReaderError> {
    if header.palmdoc.encryption != 0 {
        return Err(ReaderError::Drm);
    }
    let skel_index = header_index(&header, offsets::SKEL)
        .ok_or_else(|| malformed("KF8 header without SKEL index"))?;
    let count = usize::from(header.palmdoc.record_count);
    if count == 0 || base.saturating_add(count) >= file.pdb.record_count() {
        return Err(malformed("bad KF8 text record count"));
    }
    let text = file.decompress_records_with(&header, base, base + 1, count)?;
    let record = |rel: usize| file.pdb.record(base.saturating_add(rel));

    let ranges = match header_index(&header, offsets::FDST) {
        Some(i) => Some(fdst::parse(&record(i)?, text.len())?),
        None => None,
    };
    let (f0_start, f0_end) = ranges
        .as_ref()
        .and_then(|r| r.first().copied())
        .unwrap_or((0, text.len()));
    let flow0 = text.get(f0_start..f0_end).unwrap_or_default();

    let skels = skeleton::skeletons(&read_index(&record, skel_index)?);
    if skels.is_empty() {
        return Err(malformed("KF8 has no skeletons"));
    }
    let decode = |b: &[u8]| file.decode(b);
    let frags = match header_index(&header, offsets::FRAG) {
        Some(i) => skeleton::fragments(&read_index(&record, i)?, &decode),
        None => Vec::new(),
    };
    let assembled = skeleton::reassemble(flow0, &skels, &frags)?;
    let mut flows = fdst::split(&text, ranges.as_deref());
    if let Some(f0) = flows.first_mut() {
        *f0 = Vec::new();
    }
    drop(text);
    let frag_insert: Vec<usize> = frags.iter().map(|f| f.insert_pos).collect();

    // The NCX is optional: a broken one only costs the TOC (headings are used).
    let ncx = header_index(&header, offsets::NCX)
        .and_then(|i| read_index(&record, i).ok())
        .map(|index| ncx_entries(&index, &frag_insert, &decode))
        .unwrap_or_default();

    let mut positions: Vec<u64> = Vec::new();
    for f in &assembled {
        for (fid, off) in kindle_links::scan_pos_links(&f.data) {
            if let Some(&ins) = usize::try_from(fid).ok().and_then(|i| frag_insert.get(i)) {
                if let Some(pos) = (ins as u64).checked_add(off) {
                    positions.push(pos);
                }
            }
        }
    }
    positions.extend(ncx.iter().map(|e| e.pos));
    let utf8 = file.encoding == TextEncoding::Utf8;
    let (files, targets) = mark_targets(assembled, &positions, utf8);

    let toc = ncx
        .into_iter()
        .filter_map(|e| {
            let (chapter, anchor) = targets.get(&e.pos)?;
            Some(RawTocEntry {
                title: e.title,
                level: e.level,
                chapter: *chapter,
                anchor: Some(anchor.clone()),
            })
        })
        .collect();
    let metadata = file.metadata(fallback_title);
    let source = Kf8Source {
        file,
        files,
        flows,
        frag_insert,
        targets,
        css: Mutex::new(HashMap::new()),
    };
    Book::build(Format::Kf8, metadata, Box::new(source), toc)
}

/// Opens a standalone KF8 file (record 0 is the KF8 header).
pub(crate) fn open(file: Arc<MobiFile>, fallback_title: &str) -> Result<Book, ReaderError> {
    let header = file.record0.clone();
    build(file, header, 0, fallback_title)
}

/// Opens the KF8 part of a combo MOBI6+KF8 file. EXTH 121 is the index of the
/// KF8 record 0, preceded by a `BOUNDARY` record (a value pointing at the
/// `BOUNDARY` record itself is tolerated).
pub(crate) fn open_combo(file: Arc<MobiFile>, fallback_title: &str) -> Result<Book, ReaderError> {
    let boundary = file.kf8_boundary().ok_or(ReaderError::UnsupportedFormat)? as usize;
    if boundary == 0 {
        return Err(malformed("bad KF8 boundary"));
    }
    for candidate in [boundary, boundary + 1] {
        let Ok(raw) = file.pdb.record(candidate) else {
            continue;
        };
        if raw.starts_with(b"BOUNDARY") {
            continue;
        }
        let header = Record0::parse(raw)?;
        if !has_kf8_indices(&header) {
            return Err(malformed("combo KF8 header without SKEL index"));
        }
        return build(file, header, candidate, fallback_title);
    }
    Err(malformed("no KF8 header at the combo boundary"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insertion_points_avoid_tags_and_head() {
        let data = b"<html><head><title>t</title></head><body class=\"x\"><p id=\"a\">caf\xc3\xa9</p></body>";
        let body = body_start(data);
        assert!(data[..body].ends_with(b"<body class=\"x\">"));
        // Before <body> → right after it.
        assert_eq!(insertion_point(data, body, 3, true), body);
        // Inside `<p id="a">` → after its `>`.
        let p = body + 3;
        assert_eq!(&data[insertion_point(data, body, p, true) - 1..][..1], b">");
        // Inside the UTF-8 sequence of 'é' → after it.
        let e = data.windows(2).position(|w| w == b"\xc3\xa9").unwrap();
        assert_eq!(insertion_point(data, body, e + 1, true), e + 2);
        // Past the end → clamped.
        assert_eq!(insertion_point(data, body, 10_000, true), data.len());
    }

    #[test]
    fn markers_and_locate() {
        let files = vec![
            AssembledFile {
                start: 0,
                data: b"<body><p>one</p></body>".to_vec(),
            },
            AssembledFile {
                start: 23,
                data: b"<body><h1>two</h1></body>".to_vec(),
            },
        ];
        let (marked, targets) = mark_targets(files, &[29, 29, 9, 999], true);
        assert_eq!(targets.len(), 2);
        assert_eq!(targets[&9], (0, "kf8pos9".to_string()));
        assert_eq!(targets[&29], (1, "kf8pos29".to_string()));
        assert_eq!(
            String::from_utf8(marked[0].clone()).unwrap(),
            "<body><p>one</p></body>".replace("<p>one", "<p><a id=\"kf8pos9\"></a>one")
        );
        assert_eq!(
            String::from_utf8(marked[1].clone()).unwrap(),
            "<body><a id=\"kf8pos29\"></a><h1>two</h1></body>"
        );
    }
}
