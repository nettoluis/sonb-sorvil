//! KF8 text reassembly from the SKEL (skeleton) and FRAG (fragment) indices.
//!
//! The decompressed XHTML flow stores each original file as its *skeleton*
//! (the markup with the bodies of some elements removed) immediately followed
//! by its *fragments* (the removed content, in order). Each SKEL entry gives the
//! skeleton's byte range and fragment count; each FRAG entry gives the absolute
//! insert position (relative to the skeleton start, it is the offset in the file
//! being rebuilt), the selector of the parent element (`P-//*[@aid='X']`) and
//! the fragment length. Fragments are consumed sequentially from the text and
//! inserted one after another.
//!
//! Positions of the rebuilt file `i` are "virtual" positions
//! `[skeleton_start, skeleton_start + rebuilt_len)` — the coordinate system of
//! `kindle:pos` links and NCX entries.

use std::cell::Cell;
use std::collections::HashMap;

use crate::error::malformed;
use crate::limits::{MAX_KF8_FRAGMENTS, MAX_KF8_SKELETONS};
use crate::mobi::indx::Index;
use crate::util::find_ci;
use crate::ReaderError;

/// One SKEL entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skeleton {
    pub name: String,
    pub frag_count: usize,
    pub start: usize,
    pub length: usize,
}

/// One FRAG entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fragment {
    /// Virtual insert position (skeleton start + offset in the rebuilt file).
    pub insert_pos: usize,
    /// Selector of the parent element, e.g. `P-//*[@aid='0']`.
    pub selector: Option<String>,
    pub file_number: u64,
    pub sequence: u64,
    /// Offset of the fragment within its parent element's content.
    pub start: usize,
    pub length: usize,
}

/// A rebuilt XHTML file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssembledFile {
    /// Virtual start position (the skeleton's start in the text flow).
    pub start: usize,
    pub data: Vec<u8>,
}

impl AssembledFile {
    /// End (exclusive) of the file's virtual range.
    pub fn end(&self) -> usize {
        self.start.saturating_add(self.data.len())
    }
}

fn to_usize(v: u64) -> usize {
    usize::try_from(v).unwrap_or(usize::MAX)
}

/// SKEL entries: tag 1 = fragment count, tag 6 = (start, length).
pub fn skeletons(index: &Index) -> Vec<Skeleton> {
    index
        .entries
        .iter()
        .map(|e| Skeleton {
            name: e.key_str(),
            frag_count: to_usize(e.value(1, 0).unwrap_or(0)),
            start: to_usize(e.value(6, 0).unwrap_or(0)),
            length: to_usize(e.value(6, 1).unwrap_or(0)),
        })
        .collect()
}

/// FRAG entries: key = decimal insert position, tag 2 = selector (CNCX),
/// tag 3 = file number, tag 4 = sequence number, tag 6 = (start, length).
pub fn fragments(index: &Index, decode: &dyn Fn(&[u8]) -> String) -> Vec<Fragment> {
    index
        .entries
        .iter()
        .map(|e| {
            let key = e.key_str();
            let digits = key.trim();
            let insert_pos = if !digits.is_empty() && digits.len() <= 18 {
                digits.parse::<u64>().map_or(usize::MAX, to_usize)
            } else {
                usize::MAX
            };
            Fragment {
                insert_pos,
                selector: e.value(2, 0).and_then(|o| index.cncx_bytes(o)).map(decode),
                file_number: e.value(3, 0).unwrap_or(0),
                sequence: e.value(4, 0).unwrap_or(0),
                start: to_usize(e.value(6, 0).unwrap_or(0)),
                length: to_usize(e.value(6, 1).unwrap_or(0)),
            }
        })
        .collect()
}

/// How far the tag-boundary checks look (tags are never this long; the bound
/// keeps hostile input from making every insertion scan the whole file).
pub const ANGLE_SCAN_LIMIT: usize = 64 * 1024;

/// Reassembly work allowed per byte of text flow, on top of [`WORK_BASE`].
/// A work unit is a piece visited or a byte scanned; every skeleton and every
/// fragment (empty ones included) costs at least one. Real books use a small
/// fraction of this; hostile indices hit it and fail with `TooLarge` instead
/// of keeping a worker thread busy for minutes.
const WORK_PER_TEXT_BYTE: usize = 32;
const WORK_BASE: usize = 16 << 20;

/// Longest `aid` value considered by the selector repair.
const MAX_AID_LEN: usize = 256;

/// A rebuilt file as a list of byte ranges of the text flow ("piece table"),
/// so that inserting a fragment does not move the bytes after it. Pieces keep
/// their text offsets, so a skeleton byte can always be found again.
struct Pieces {
    list: Vec<(usize, usize)>,
    len: usize,
    /// Work units spent so far (see [`WORK_PER_TEXT_BYTE`]).
    work: Cell<usize>,
}

impl Pieces {
    fn new(first: (usize, usize)) -> Pieces {
        let len = first.1.saturating_sub(first.0);
        Pieces {
            list: if len > 0 { vec![first] } else { Vec::new() },
            len,
            work: Cell::new(0),
        }
    }

    fn charge(&self, units: usize) {
        self.work.set(self.work.get().saturating_add(units));
    }

    /// `(piece index, offset in piece)` of position `at` (`at >= len` → past the end).
    fn locate(&self, at: usize) -> (usize, usize) {
        if at >= self.len {
            return (self.list.len(), 0);
        }
        let mut acc = 0usize;
        for (i, &(s, e)) in self.list.iter().enumerate() {
            let l = e.saturating_sub(s);
            if at < acc + l {
                self.charge(i + 1);
                return (i, at - acc);
            }
            acc += l;
        }
        self.charge(self.list.len());
        (self.list.len(), 0)
    }

    fn insert(&mut self, at: usize, piece: (usize, usize)) {
        let l = piece.1.saturating_sub(piece.0);
        if l == 0 {
            return;
        }
        let (i, k) = self.locate(at.min(self.len));
        // The pieces after the insertion point are moved.
        self.charge(self.list.len().saturating_sub(i));
        if k == 0 {
            self.list.insert(i.min(self.list.len()), piece);
        } else if let Some(&(s, e)) = self.list.get(i) {
            if let Some(slot) = self.list.get_mut(i) {
                *slot = (s, s + k);
            }
            self.list.insert(i + 1, piece);
            self.list.insert(i + 2, (s + k, e));
        }
        self.len += l;
    }

    /// The last `<` or `>` before `at` (within [`ANGLE_SCAN_LIMIT`] bytes).
    fn last_angle_before(&self, text: &[u8], at: usize) -> Option<u8> {
        let (i, k) = self.locate(at);
        let mut idx = i;
        let mut limit = k;
        let mut budget = ANGLE_SCAN_LIMIT;
        loop {
            if let Some(&(s, e)) = self.list.get(idx) {
                let end = if idx == i { s + limit } else { e }.min(e);
                let start = end.saturating_sub(budget).max(s);
                let slice = text.get(start..end).unwrap_or_default();
                let found = slice.iter().rposition(|&b| b == b'<' || b == b'>');
                self.charge(1 + slice.len() - found.unwrap_or(0));
                if let Some(p) = found {
                    return slice.get(p).copied();
                }
                budget = budget.saturating_sub(slice.len());
            }
            if idx == 0 || budget == 0 {
                return None;
            }
            idx -= 1;
            limit = usize::MAX;
        }
    }

    /// The first `<` or `>` at or after `at` (within [`ANGLE_SCAN_LIMIT`] bytes).
    fn first_angle_from(&self, text: &[u8], at: usize) -> Option<u8> {
        let (i, k) = self.locate(at);
        let mut budget = ANGLE_SCAN_LIMIT;
        for (idx, &(s, e)) in self.list.iter().enumerate().skip(i) {
            let from = if idx == i { s + k } else { s };
            let to = e.min(from.saturating_add(budget));
            let slice = text.get(from..to).unwrap_or_default();
            let found = slice.iter().position(|&b| b == b'<' || b == b'>');
            self.charge(1 + found.map_or(slice.len(), |p| p + 1));
            if let Some(p) = found {
                return slice.get(p).copied();
            }
            budget = budget.saturating_sub(slice.len());
            if budget == 0 {
                break;
            }
        }
        None
    }

    /// True if `at` falls inside a tag (between `<` and `>`).
    fn inside_tag(&self, text: &[u8], at: usize) -> bool {
        self.last_angle_before(text, at) == Some(b'<')
            || self.first_angle_from(text, at) == Some(b'>')
    }

    /// Rebuilt position just after the text byte at offset `byte`, which must
    /// be a skeleton byte (those are never removed: it is in exactly one piece).
    fn position_after(&self, byte: usize) -> Option<usize> {
        let mut acc = 0usize;
        for (i, &(s, e)) in self.list.iter().enumerate() {
            if (s..e).contains(&byte) {
                self.charge(i + 1);
                return Some(acc + (byte - s) + 1);
            }
            acc += e.saturating_sub(s);
        }
        self.charge(self.list.len());
        None
    }

    fn materialize(&self, text: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.len);
        for &(s, e) in &self.list {
            out.extend_from_slice(text.get(s..e).unwrap_or_default());
        }
        out
    }
}

/// The `aid` value of a selector like `P-//*[@aid='0']`.
fn selector_aid(selector: &str) -> Option<&str> {
    let i = selector.find("@aid=")?;
    let rest = selector.get(i + 5..)?;
    let quote = rest.chars().next().filter(|c| *c == '\'' || *c == '"')?;
    let inner = rest.get(1..)?;
    let end = inner.find(quote)?;
    inner.get(..end).filter(|s| !s.is_empty())
}

/// For every `aid="X"` / `aid='X'` of the skeleton `text[start..end]`, the text
/// offset of the `>` that closes its start tag (keys lowercased, first
/// occurrence wins). One linear pass per skeleton, so each repaired fragment
/// costs a lookup instead of a copy and scan of the whole rebuilt file.
fn aid_tag_ends(text: &[u8], start: usize, end: usize) -> HashMap<Vec<u8>, usize> {
    let skel = text.get(start..end).unwrap_or_default();
    let mut map = HashMap::new();
    let mut from = 0;
    // First `>` at or after the latest occurrence (`skel.len()`: none left).
    let mut gt = 0;
    while let Some(i) = find_ci(skel, b"aid=", from) {
        from = i + 4;
        let Some(&quote) = skel.get(from).filter(|&&c| c == b'"' || c == b'\'') else {
            continue;
        };
        let value_start = from + 1;
        let window = skel
            .get(value_start..skel.len().min(value_start + MAX_AID_LEN + 1))
            .unwrap_or_default();
        let Some(value) = window
            .iter()
            .position(|&c| c == quote)
            .filter(|&n| n > 0)
            .and_then(|n| window.get(..n))
        else {
            continue;
        };
        if gt < i {
            gt = skel
                .get(i..)
                .and_then(|rest| rest.iter().position(|&b| b == b'>'))
                .map_or(skel.len(), |p| i + p);
        }
        if gt < skel.len() {
            map.entry(value.to_ascii_lowercase()).or_insert(start + gt);
        }
    }
    map
}

/// Rebuilds every file. Fails on inconsistent sizes (fragments that would
/// produce more bytes than the text holds), and with `TooLarge` past the
/// skeleton / fragment caps or the work budget. Bad insert positions are
/// repaired via the selector's `aid`, or the fragment is appended.
pub fn reassemble(
    text: &[u8],
    skels: &[Skeleton],
    frags: &[Fragment],
) -> Result<Vec<AssembledFile>, ReaderError> {
    if skels.len() > MAX_KF8_SKELETONS || frags.len() > MAX_KF8_FRAGMENTS {
        return Err(ReaderError::TooLarge);
    }
    let budget = text.len();
    let work_limit = text
        .len()
        .saturating_mul(WORK_PER_TEXT_BYTE)
        .saturating_add(WORK_BASE);
    let mut work = 0usize;
    let mut used = 0usize;
    let mut next_frag = 0usize;
    let mut files = Vec::with_capacity(skels.len());
    for skel in skels {
        if skel.frag_count > MAX_KF8_FRAGMENTS {
            return Err(ReaderError::TooLarge);
        }
        let s_start = skel.start.min(text.len());
        let s_end = skel.start.saturating_add(skel.length).min(text.len());
        // Declared sizes: every text byte belongs to one skeleton or fragment,
        // so a valid index never claims more than the text holds.
        used = used.saturating_add(skel.length);
        if used > budget {
            return Err(malformed("KF8 skeletons exceed the text size"));
        }
        let mut pieces = Pieces::new((s_start, s_end));
        pieces.charge(1);
        // Built on the first fragment of the skeleton that needs a repair.
        let mut aid_ends: Option<HashMap<Vec<u8>, usize>> = None;
        let mut base = skel.start.saturating_add(skel.length);
        for _ in 0..skel.frag_count {
            let Some(frag) = frags.get(next_frag) else {
                break;
            };
            next_frag += 1;
            pieces.charge(1);
            let f_start = base.min(text.len());
            let f_end = base.saturating_add(frag.length).min(text.len());
            base = base.saturating_add(frag.length);
            used = used.saturating_add(frag.length);
            if used > budget {
                return Err(malformed("KF8 fragments exceed the text size"));
            }
            let mut at = frag
                .insert_pos
                .checked_sub(skel.start)
                .filter(|&p| p <= pieces.len && !pieces.inside_tag(text, p));
            if at.is_none() {
                at = frag
                    .selector
                    .as_deref()
                    .and_then(selector_aid)
                    .and_then(|aid| {
                        let ends = aid_ends.get_or_insert_with(|| {
                            pieces.charge(2 * (s_end - s_start));
                            aid_tag_ends(text, s_start, s_end)
                        });
                        ends.get(aid.to_ascii_lowercase().as_bytes()).copied()
                    })
                    .and_then(|gt| pieces.position_after(gt))
                    .map(|p| p.saturating_add(frag.start))
                    .filter(|&p| p <= pieces.len);
            }
            pieces.insert(at.unwrap_or(pieces.len), (f_start, f_end));
            if work.saturating_add(pieces.work.get()) > work_limit {
                return Err(ReaderError::TooLarge);
            }
        }
        work = work.saturating_add(pieces.work.get());
        if work > work_limit {
            return Err(ReaderError::TooLarge);
        }
        files.push(AssembledFile {
            start: skel.start,
            data: pieces.materialize(text),
        });
    }
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frag(insert_pos: usize, aid: &str, start: usize, length: usize) -> Fragment {
        Fragment {
            insert_pos,
            selector: Some(format!("P-//*[@aid='{aid}']")),
            file_number: 0,
            sequence: 0,
            start,
            length,
        }
    }

    #[test]
    fn pieces_insert_and_angles() {
        let text = b"<a><b></b></a>XYZ";
        let mut p = Pieces::new((0, 14));
        assert!(!p.inside_tag(text, 3));
        assert!(p.inside_tag(text, 2));
        p.insert(6, (14, 17));
        assert_eq!(p.materialize(text), b"<a><b>XYZ</b></a>");
        assert!(!p.inside_tag(text, 9));
        assert!(p.inside_tag(text, 10));
        p.insert(0, (14, 15));
        p.insert(p.len, (16, 17));
        assert_eq!(p.materialize(text), b"X<a><b>XYZ</b></a>Z");
    }

    #[test]
    fn selector_parsing() {
        assert_eq!(selector_aid("P-//*[@aid='UGI1']"), Some("UGI1"));
        assert_eq!(selector_aid("P-//*[@aid=\"x\"]"), Some("x"));
        assert_eq!(selector_aid("nothing"), None);
    }

    #[test]
    fn bad_insert_position_repaired_by_aid() {
        let skel = b"<html><body aid=\"0\"></body></html>";
        let mut text = skel.to_vec();
        text.extend_from_slice(b"<p>a</p>");
        let skels = [Skeleton {
            name: "S".into(),
            frag_count: 1,
            start: 0,
            length: skel.len(),
        }];
        // Insert position 3 is inside "<html>": repaired via aid='0'.
        let files = reassemble(&text, &skels, &[frag(3, "0", 0, 8)]).unwrap();
        assert_eq!(
            files[0].data,
            b"<html><body aid=\"0\"><p>a</p></body></html>".to_vec()
        );
        // Unknown aid → appended at the end.
        let files = reassemble(&text, &skels, &[frag(3, "nope", 0, 8)]).unwrap();
        assert!(files[0].data.ends_with(b"</html><p>a</p>"));
    }
}
