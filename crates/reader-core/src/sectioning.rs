//! Splits a normalized chapter into sections of at most [`SECTION_CHAR_LIMIT`]
//! UTF-16 units, always at block boundaries (a single oversized block is split at
//! a whitespace boundary first). The split is deterministic, so the plan computed
//! at `open` and the sections produced later always agree.

use crate::html::Chapter;
use crate::model::{utf16_len, Block, Span};
use crate::util::to_u32;

/// Maximum UTF-16 units per section.
pub const SECTION_CHAR_LIMIT: u32 = 30_000;

/// One section-sized piece of a chapter.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Part {
    pub blocks: Vec<Block>,
    pub anchors: Vec<(String, u32)>,
    pub char_count: u32,
}

/// Splits `chapter` into parts of at most `limit` UTF-16 units (minimum count of
/// parts, balanced sizes). Always returns at least one part.
pub(crate) fn split_chapter(chapter: Chapter, limit: u32) -> Vec<Part> {
    let limit = limit.max(2);
    let Chapter { blocks, anchors } = chapter;

    // 1. Split oversized blocks, remembering where each original block went.
    let mut new_index = Vec::with_capacity(blocks.len());
    let mut flat: Vec<Block> = Vec::with_capacity(blocks.len());
    for block in blocks {
        new_index.push(flat.len());
        if block.char_count() > limit {
            flat.extend(split_block(block, limit));
        } else {
            flat.push(block);
        }
    }
    let sizes: Vec<u32> = flat.iter().map(Block::char_count).collect();
    let total = sizes.iter().fold(0u32, |a, &s| a.saturating_add(s));
    let remap = |idx: u32| -> usize {
        new_index
            .get(idx as usize)
            .copied()
            .unwrap_or_else(|| flat.len().saturating_sub(1))
    };

    if total <= limit {
        let anchors = anchors
            .into_iter()
            .map(|(id, i)| (id, to_u32(remap(i))))
            .collect();
        return vec![Part {
            blocks: flat,
            anchors,
            char_count: total,
        }];
    }

    // 2. Minimum number of parts, then the smallest max-size achieving it.
    let max_block = sizes.iter().copied().max().unwrap_or(0).max(1);
    let n = greedy_starts(&sizes, limit).len();
    let (mut lo, mut hi) = (max_block.min(limit), limit);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if greedy_starts(&sizes, mid).len() <= n {
            hi = mid;
        } else {
            lo = mid + 1;
        }
    }
    let starts = greedy_starts(&sizes, lo);

    // 3. Materialize parts and re-home anchors.
    let anchor_positions: Vec<(String, usize)> =
        anchors.into_iter().map(|(id, i)| (id, remap(i))).collect();
    let mut parts: Vec<Part> = Vec::with_capacity(starts.len());
    let mut iter = flat.into_iter();
    for (pi, &start) in starts.iter().enumerate() {
        let end = starts.get(pi + 1).copied().unwrap_or(sizes.len());
        let count = end.saturating_sub(start);
        let blocks: Vec<Block> = iter.by_ref().take(count).collect();
        let char_count = sizes
            .get(start..end)
            .unwrap_or(&[])
            .iter()
            .fold(0u32, |a, &s| a.saturating_add(s));
        parts.push(Part {
            blocks,
            anchors: Vec::new(),
            char_count,
        });
    }
    for (id, pos) in anchor_positions {
        let pi = starts.partition_point(|&s| s <= pos).saturating_sub(1);
        let start = starts.get(pi).copied().unwrap_or(0);
        if let Some(part) = parts.get_mut(pi) {
            part.anchors.push((id, to_u32(pos.saturating_sub(start))));
        }
    }
    parts
}

/// Start indices of greedy parts where each part's size is ≤ `max` (blocks larger
/// than `max` get a part of their own).
fn greedy_starts(sizes: &[u32], max: u32) -> Vec<usize> {
    let mut starts = vec![0usize];
    let mut acc: u32 = 0;
    for (i, &s) in sizes.iter().enumerate() {
        if acc > 0 && acc.saturating_add(s) > max {
            starts.push(i);
            acc = 0;
        }
        acc = acc.saturating_add(s);
    }
    starts
}

/// Makes `parts` exactly `planned` long (merging extras into the last part, or
/// padding with empty parts). Only matters if a source is non-deterministic.
pub(crate) fn fit_parts(parts: &mut Vec<Part>, planned: usize) {
    let planned = planned.max(1);
    while parts.len() > planned {
        let Some(extra) = parts.pop() else { break };
        if let Some(last) = parts.last_mut() {
            let offset = to_u32(last.blocks.len());
            last.anchors.extend(
                extra
                    .anchors
                    .into_iter()
                    .map(|(id, i)| (id, i.saturating_add(offset))),
            );
            last.blocks.extend(extra.blocks);
            last.char_count = last.char_count.saturating_add(extra.char_count);
        }
    }
    while parts.len() < planned {
        parts.push(Part {
            blocks: Vec::new(),
            anchors: Vec::new(),
            char_count: 0,
        });
    }
}

/// Splits one block whose text exceeds `limit` into pieces of at most `limit`
/// UTF-16 units, preferring whitespace boundaries.
fn split_block(block: Block, limit: u32) -> Vec<Block> {
    match block {
        Block::Pre { text } => split_text_points(&text, limit)
            .into_iter()
            .map(|text| Block::Pre { text })
            .collect(),
        Block::Paragraph { spans, align } => split_spans(spans, limit)
            .into_iter()
            .map(|spans| Block::Paragraph { spans, align })
            .collect(),
        Block::Heading { level, spans } => split_spans(spans, limit)
            .into_iter()
            .map(|spans| Block::Heading { level, spans })
            .collect(),
        Block::Quote { spans } => split_spans(spans, limit)
            .into_iter()
            .map(|spans| Block::Quote { spans })
            .collect(),
        Block::ListItem {
            ordered,
            depth,
            spans,
        } => split_spans(spans, limit)
            .into_iter()
            .map(|spans| Block::ListItem {
                ordered,
                depth,
                spans,
            })
            .collect(),
        other => vec![other],
    }
}

/// Cut points (UTF-16 offsets) for a text of the given chars.
fn cut_points<I: Iterator<Item = char>>(chars: I, limit: u32) -> Vec<u32> {
    // (offset after char, is whitespace)
    let mut ends: Vec<(u32, bool)> = Vec::new();
    let mut pos: u32 = 0;
    for c in chars {
        pos = pos.saturating_add(c.len_utf16() as u32);
        ends.push((pos, c.is_whitespace()));
    }
    let total = pos;
    let mut cuts = Vec::new();
    let mut start: u32 = 0;
    while total.saturating_sub(start) > limit {
        let hard_max = start.saturating_add(limit);
        let soft_min = start.saturating_add(limit / 2);
        // Last char end ≤ hard_max.
        let upto = ends.partition_point(|&(e, _)| e <= hard_max);
        let window = ends.get(..upto).unwrap_or(&[]);
        let ws_cut = window
            .iter()
            .rev()
            .take_while(|&&(e, _)| e > soft_min)
            .find(|&&(_, ws)| ws)
            .map(|&(e, _)| e);
        let cut = ws_cut
            .or_else(|| window.last().map(|&(e, _)| e).filter(|&e| e > start))
            .unwrap_or_else(|| {
                // A single char wider than the window (cannot happen for limit ≥ 2).
                ends.get(upto).map_or(total, |&(e, _)| e)
            });
        cuts.push(cut);
        start = cut;
    }
    cuts
}

fn split_text_points(text: &str, limit: u32) -> Vec<String> {
    let cuts = cut_points(text.chars(), limit);
    let mut out = Vec::with_capacity(cuts.len() + 1);
    let mut current = String::new();
    let mut pos: u32 = 0;
    let mut next = cuts.iter().copied().peekable();
    for c in text.chars() {
        current.push(c);
        pos = pos.saturating_add(c.len_utf16() as u32);
        if next.peek() == Some(&pos) {
            next.next();
            out.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() || out.is_empty() {
        out.push(current);
    }
    out
}

fn split_spans(spans: Vec<Span>, limit: u32) -> Vec<Vec<Span>> {
    let cuts = cut_points(spans.iter().flat_map(|s| s.text.chars()), limit);
    if cuts.is_empty() {
        return vec![spans];
    }
    let mut out: Vec<Vec<Span>> = Vec::with_capacity(cuts.len() + 1);
    let mut current: Vec<Span> = Vec::new();
    let mut pos: u32 = 0;
    let mut next = cuts.iter().copied().peekable();
    for span in spans {
        let mut piece = String::new();
        for c in span.text.chars() {
            piece.push(c);
            pos = pos.saturating_add(c.len_utf16() as u32);
            if next.peek() == Some(&pos) {
                next.next();
                current.push(Span {
                    text: std::mem::take(&mut piece),
                    style: span.style,
                    link: span.link.clone(),
                });
                out.push(std::mem::take(&mut current));
            }
        }
        if !piece.is_empty() {
            current.push(Span {
                text: piece,
                style: span.style,
                link: span.link,
            });
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out.retain(|p| p.iter().any(|s| utf16_len(&s.text) > 0));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Align;

    fn para(text: &str) -> Block {
        Block::Paragraph {
            spans: vec![Span {
                text: text.to_string(),
                style: 0,
                link: None,
            }],
            align: Align::Start,
        }
    }

    #[test]
    fn small_chapter_is_one_part() {
        let ch = Chapter {
            blocks: vec![para("a"), para("b")],
            anchors: vec![("x".into(), 1)],
        };
        let parts = split_chapter(ch, 100);
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0].char_count, 2);
        assert_eq!(parts[0].anchors, vec![("x".to_string(), 1)]);
    }

    #[test]
    fn balanced_split_and_anchor_remap() {
        let blocks: Vec<Block> = (0..10).map(|_| para(&"x".repeat(30))).collect();
        let ch = Chapter {
            blocks,
            anchors: vec![("a7".into(), 7)],
        };
        let parts = split_chapter(ch, 100);
        // 300 chars in blocks of 30, limit 100 → at most 3 blocks per part → 4 parts.
        assert_eq!(parts.len(), 4);
        assert!(parts.iter().all(|p| p.char_count <= 100));
        let total: usize = parts.iter().map(|p| p.blocks.len()).sum();
        assert_eq!(total, 10);
        let (pi, part) = parts
            .iter()
            .enumerate()
            .find(|(_, p)| !p.anchors.is_empty())
            .unwrap();
        let before: usize = parts[..pi].iter().map(|p| p.blocks.len()).sum();
        assert_eq!(before + part.anchors[0].1 as usize, 7);
    }

    #[test]
    fn oversized_block_splits_at_whitespace() {
        let word = "abcd ";
        let text = word.repeat(100); // 500 chars
        let parts = split_text_points(&text, 120);
        assert!(parts.iter().all(|p| utf16_len(p) <= 120));
        assert_eq!(parts.concat(), text);
        assert!(parts[..parts.len() - 1].iter().all(|p| p.ends_with(' ')));
    }

    #[test]
    fn surrogate_pairs_never_split() {
        let text = "😀".repeat(100); // 200 units, no whitespace
        let parts = split_text_points(&text, 51);
        assert!(parts.iter().all(|p| utf16_len(p) <= 51));
        assert_eq!(parts.concat(), text);
    }
}
