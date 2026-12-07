//! MOBI6: one HTML stream split into chapters at `<mbp:pagebreak/>`.
//!
//! `<a filepos=N>` targets are byte offsets into the raw decompressed text, so
//! before anything else an empty `<a id="fileposN"></a>` marker is inserted at
//! each target (never inside a tag). Chapters are then byte ranges of the marked
//! text, decoded and normalized lazily.

use std::collections::HashMap;
use std::sync::Arc;

use crate::book::{internal_link, Book, RawTocEntry, SectionLookup, Source};
use crate::error::malformed;
use crate::html::{normalize, tokenize, Attrs, Chapter, HtmlSink, Resolver};
use crate::mobi::{MobiFile, TextEncoding};
use crate::model::Format;
use crate::util::{collapse_ws, external_link, find_ci};
use crate::ReaderError;

const PAGEBREAK: &[u8] = b"<mbp:pagebreak";
/// Stop collecting TOC links after this much non-link text following the last one.
const TOC_TRAILING_TEXT: usize = 500;

/// The marked-up text and its chapter ranges.
#[derive(Debug)]
pub(crate) struct Prepared {
    pub text: Vec<u8>,
    /// `[start, end)` byte ranges of chapters in `text`.
    pub chunks: Vec<(usize, usize)>,
    /// filepos value → byte position of its marker in `text`.
    pub markers: HashMap<u64, usize>,
}

/// Collects every `filepos=N` value in the raw text.
fn collect_fileposes(raw: &[u8]) -> Vec<u64> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(i) = find_ci(raw, b"filepos", from) {
        let mut j = i + b"filepos".len();
        from = j;
        while raw.get(j).is_some_and(|b| b.is_ascii_whitespace()) {
            j += 1;
        }
        if raw.get(j) != Some(&b'=') {
            continue;
        }
        j += 1;
        while raw
            .get(j)
            .is_some_and(|b| b.is_ascii_whitespace() || *b == b'"' || *b == b'\'')
        {
            j += 1;
        }
        let start = j;
        while raw.get(j).is_some_and(u8::is_ascii_digit) {
            j += 1;
        }
        let digits = raw.get(start..j).unwrap_or(&[]);
        if digits.is_empty() || digits.len() > 18 {
            continue;
        }
        let value = digits
            .iter()
            .fold(0u64, |acc, d| acc * 10 + u64::from(d - b'0'));
        out.push(value);
        from = j;
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// Position just after the tag that starts at `start` (`raw[start] == b'<'`).
fn tag_end(raw: &[u8], start: usize) -> usize {
    let mut j = start;
    while let Some(&b) = raw.get(j) {
        j += 1;
        if b == b'>' {
            return j;
        }
    }
    raw.len()
}

fn is_pagebreak_at(raw: &[u8], pos: usize) -> bool {
    raw.get(pos..pos + PAGEBREAK.len())
        .is_some_and(|w| w.eq_ignore_ascii_case(PAGEBREAK))
        && raw
            .get(pos + PAGEBREAK.len())
            .is_none_or(|b| matches!(b, b'/' | b'>') || b.is_ascii_whitespace())
}

/// Adjusts filepos targets to safe insertion points: never inside a tag, never
/// right before a page break (the target belongs to the next chapter), never in
/// the middle of a UTF-8 sequence.
fn insertion_points(raw: &[u8], targets: &[u64], utf8: bool) -> Vec<(usize, u64)> {
    let mut points = Vec::with_capacity(targets.len());
    let mut in_tag = false;
    let mut tag_start = 0usize;
    let mut scanned = 0usize;
    for &t in targets {
        let Ok(t_us) = usize::try_from(t) else {
            continue;
        };
        if t_us >= raw.len() {
            continue;
        }
        while scanned < t_us {
            match raw.get(scanned) {
                Some(b'<') => {
                    in_tag = true;
                    tag_start = scanned;
                }
                Some(b'>') => in_tag = false,
                _ => {}
            }
            scanned += 1;
        }
        let mut pos = if in_tag {
            tag_end(raw, tag_start)
        } else {
            t_us
        };
        // Skip page breaks (and their end tags) that immediately follow.
        loop {
            let mut p = pos;
            while raw.get(p).is_some_and(|b| b.is_ascii_whitespace()) {
                p += 1;
            }
            if is_pagebreak_at(raw, p) {
                pos = tag_end(raw, p);
                let mut q = pos;
                while raw.get(q).is_some_and(|b| b.is_ascii_whitespace()) {
                    q += 1;
                }
                if raw
                    .get(q..q + 16)
                    .is_some_and(|w| w.eq_ignore_ascii_case(b"</mbp:pagebreak>"))
                {
                    pos = q + 16;
                }
            } else {
                break;
            }
        }
        if utf8 {
            while raw.get(pos).is_some_and(|b| b & 0xC0 == 0x80) {
                pos += 1;
            }
        }
        points.push((pos.min(raw.len()), t));
    }
    points.sort_unstable();
    points
}

/// True if the byte range has visible text outside tags or an image.
fn has_content(raw: &[u8]) -> bool {
    if find_ci(raw, b"<img", 0).is_some() {
        return true;
    }
    let mut in_tag = false;
    let mut in_entity = false;
    for &b in raw {
        match b {
            b'<' => in_tag = true,
            b'>' => in_tag = false,
            _ if in_tag => {}
            b'&' => in_entity = true,
            b';' if in_entity => in_entity = false,
            _ if in_entity => {}
            _ if !b.is_ascii_whitespace() => return true,
            _ => {}
        }
    }
    false
}

/// Inserts filepos markers and splits the text into chapters.
pub(crate) fn prepare(raw: &[u8], utf8: bool) -> Prepared {
    let targets = collect_fileposes(raw);
    let points = insertion_points(raw, &targets, utf8);
    let mut text = Vec::with_capacity(raw.len() + points.len() * 32);
    let mut markers = HashMap::with_capacity(points.len());
    let mut copied = 0usize;
    for &(pos, value) in &points {
        text.extend_from_slice(raw.get(copied..pos).unwrap_or(&[]));
        copied = pos.max(copied);
        markers.insert(value, text.len());
        text.extend_from_slice(format!("<a id=\"filepos{value}\"></a>").as_bytes());
    }
    text.extend_from_slice(raw.get(copied..).unwrap_or(&[]));

    // Split at page breaks.
    let mut ranges = Vec::new();
    let mut start = 0usize;
    let mut from = 0usize;
    while let Some(p) = find_ci(&text, PAGEBREAK, from) {
        if !is_pagebreak_at(&text, p) {
            from = p + 1;
            continue;
        }
        ranges.push((start, p));
        start = tag_end(&text, p);
        from = start;
    }
    ranges.push((start, text.len()));

    // Merge empty chunks into the following one (or the previous, at the end).
    let mut chunks: Vec<(usize, usize)> = Vec::with_capacity(ranges.len());
    let mut pending_start: Option<usize> = None;
    for (s, e) in ranges {
        let s = pending_start.take().unwrap_or(s);
        if has_content(text.get(s..e).unwrap_or(&[])) {
            chunks.push((s, e));
        } else {
            pending_start = Some(s);
        }
    }
    if let Some(s) = pending_start {
        match chunks.last_mut() {
            Some(last) => last.1 = text.len(),
            None => chunks.push((s, text.len())),
        }
    }
    Prepared {
        text,
        chunks,
        markers,
    }
}

pub(crate) struct Mobi6Source {
    file: Arc<MobiFile>,
    prepared: Prepared,
}

impl Mobi6Source {
    fn chunk_of(&self, pos: usize) -> usize {
        self.prepared
            .chunks
            .partition_point(|&(s, _)| s <= pos)
            .saturating_sub(1)
    }

    fn decode_range(&self, start: usize, end: usize) -> String {
        self.file
            .decode(self.prepared.text.get(start..end).unwrap_or(&[]))
    }

    /// TOC from the guide's `<reference type="toc" filepos=N>` page.
    fn guide_toc(&self) -> Vec<RawTocEntry> {
        let text = &self.prepared.text;
        let head_end = find_ci(text, b"<body", 0).unwrap_or_else(|| text.len().min(64 * 1024));
        let mut guide = GuideSink::default();
        tokenize(&self.decode_range(0, head_end), &mut guide);
        let Some(pos) = guide
            .toc
            .and_then(|n| self.prepared.markers.get(&n).copied())
        else {
            return Vec::new();
        };
        let chunk = self.chunk_of(pos);
        let end = self
            .prepared
            .chunks
            .get(chunk)
            .map_or(text.len(), |&(_, e)| e);
        let mut sink = TocSink::default();
        tokenize(&self.decode_range(pos, end), &mut sink);
        sink.entries
            .into_iter()
            .filter_map(|(filepos, title, level)| {
                let &p = self.prepared.markers.get(&filepos)?;
                Some(RawTocEntry {
                    title,
                    level,
                    chapter: self.chunk_of(p),
                    anchor: Some(format!("filepos{filepos}")),
                })
            })
            .collect()
    }
}

struct Mobi6Resolver<'a> {
    src: &'a Mobi6Source,
    lookup: &'a dyn SectionLookup,
}

fn parse_number(s: &str) -> Option<u64> {
    let digits: String = s
        .trim()
        .trim_matches(['"', '\''])
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    if digits.is_empty() || digits.len() > 18 {
        return None;
    }
    digits.parse().ok()
}

impl Resolver for Mobi6Resolver<'_> {
    fn link(&self, attrs: &Attrs) -> Option<String> {
        if let Some(n) = attrs.get("filepos").and_then(parse_number) {
            let &pos = self.src.prepared.markers.get(&n)?;
            let anchor = format!("filepos{n}");
            return internal_link(self.lookup, self.src.chunk_of(pos), Some(&anchor));
        }
        external_link(attrs.get("href")?).flatten()
    }

    fn image(&self, attrs: &Attrs) -> Option<String> {
        let n = attrs.get("recindex").and_then(parse_number)?;
        let index = self.src.file.image_record_index(u32::try_from(n).ok()?)?;
        Some(format!("rec:{index}"))
    }
}

impl Source for Mobi6Source {
    fn chapter_count(&self) -> usize {
        self.prepared.chunks.len()
    }

    fn chapter_size_bound(&self, chapter: usize) -> Option<u64> {
        let &(s, e) = self.prepared.chunks.get(chapter)?;
        Some(e.saturating_sub(s) as u64)
    }

    fn load_chapter(
        &self,
        chapter: usize,
        lookup: &dyn SectionLookup,
    ) -> Result<Chapter, ReaderError> {
        let &(s, e) = self
            .prepared
            .chunks
            .get(chapter)
            .ok_or_else(|| ReaderError::NotFound(format!("chapter {chapter}")))?;
        let html = self.decode_range(s, e);
        Ok(normalize(&html, &Mobi6Resolver { src: self, lookup }))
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

/// Finds `<reference type="toc" filepos=N>` in the head.
#[derive(Default)]
struct GuideSink {
    toc: Option<u64>,
}

impl HtmlSink for GuideSink {
    fn start(&mut self, name: &str, attrs: &Attrs, _self_closing: bool) {
        if name == "reference"
            && self.toc.is_none()
            && attrs
                .get("type")
                .is_some_and(|t| t.trim().eq_ignore_ascii_case("toc"))
        {
            self.toc = attrs.get("filepos").and_then(parse_number);
        }
    }
    fn end(&mut self, _name: &str) {}
    fn text(&mut self, _text: &str) {}
}

/// Collects `<a filepos=N>title</a>` entries of a TOC page.
#[derive(Default)]
struct TocSink {
    entries: Vec<(u64, String, u8)>,
    current: Option<(u64, String)>,
    depth: u8,
    trailing_text: usize,
    done: bool,
}

impl HtmlSink for TocSink {
    fn start(&mut self, name: &str, attrs: &Attrs, self_closing: bool) {
        if self.done {
            return;
        }
        match name {
            "a" => {
                if let Some(n) = attrs.get("filepos").and_then(parse_number) {
                    if !self_closing {
                        self.current = Some((n, String::new()));
                    }
                }
            }
            "blockquote" | "ul" | "ol" | "dl" if !self_closing => {
                self.depth = self.depth.saturating_add(1);
            }
            _ => {}
        }
    }

    fn end(&mut self, name: &str) {
        if self.done {
            return;
        }
        match name {
            "a" => {
                if let Some((n, title)) = self.current.take() {
                    let title = collapse_ws(&title);
                    if !title.is_empty() {
                        self.entries
                            .push((n, title, self.depth.saturating_add(1).min(8)));
                        self.trailing_text = 0;
                    }
                }
            }
            "blockquote" | "ul" | "ol" | "dl" => self.depth = self.depth.saturating_sub(1),
            _ => {}
        }
    }

    fn text(&mut self, text: &str) {
        if self.done {
            return;
        }
        match self.current.as_mut() {
            Some((_, title)) => title.push_str(text),
            None if !self.entries.is_empty() => {
                self.trailing_text += text.chars().filter(|c| !c.is_whitespace()).count();
                if self.trailing_text > TOC_TRAILING_TEXT {
                    self.done = true;
                }
            }
            None => {}
        }
    }
}

/// Opens the MOBI6 part of `file`.
pub(crate) fn open(file: Arc<MobiFile>, fallback_title: &str) -> Result<Book, ReaderError> {
    let raw = file.text()?;
    if raw.is_empty() {
        return Err(malformed("empty MOBI text"));
    }
    let prepared = prepare(&raw, file.encoding == TextEncoding::Utf8);
    drop(raw);
    let metadata = file.metadata(fallback_title);
    let source = Mobi6Source { file, prepared };
    let toc = source.guide_toc();
    Book::build(Format::Mobi6, metadata, Box::new(source), toc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markers_inserted_outside_tags() {
        let raw = b"<p>ab</p><a filepos=3>x</a><a filepos=\"0000000011\">y</a>";
        let p = prepare(raw, true);
        let s = String::from_utf8(p.text.clone()).unwrap();
        // filepos 3 → inside "<p>"? offset 3 is just after "<p>" → fine.
        assert!(s.starts_with("<p><a id=\"filepos3\"></a>ab</p>"), "{s}");
        // filepos 11 is inside the "<a filepos=3>" tag → moved after it.
        assert!(s.contains("<a filepos=3><a id=\"filepos11\"></a>x"), "{s}");
        assert_eq!(p.chunks.len(), 1);
    }

    #[test]
    fn pagebreak_split_and_marker_moves_past_break() {
        let head = "<p>one <a filepos=0000000000>t</a></p>";
        let rest =
            "<mbp:pagebreak/><p>two</p><MBP:PAGEBREAK></mbp:pagebreak><p>3</p><mbp:pagebreak />  ";
        let target = head.len();
        let html = format!(
            "{}{rest}",
            head.replace("0000000000", &format!("{target:010}"))
        );
        let p = prepare(html.as_bytes(), true);
        assert_eq!(p.chunks.len(), 3);
        let pos = p.markers[&(target as u64)];
        assert!(pos >= p.chunks[1].0 && pos < p.chunks[1].1);
    }
}
