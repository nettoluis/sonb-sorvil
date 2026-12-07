//! A deliberately tiny CSS engine for the normalizer.
//!
//! Supported selectors: `tag`, `.class`, `tag.class`, several classes
//! (`.a.b`, `p.a.b`) and comma-separated lists of those. Anything else
//! (descendant/child combinators, ids, attributes, pseudo-classes, `*`) is
//! ignored, as are at-rules (`@media`, `@font-face`, `@page`… with their blocks).
//!
//! Supported properties: `font-weight`, `font-style`, `text-decoration`,
//! `text-align`, `vertical-align: super|sub`, `font-family` containing
//! `monospace`, the `font` shorthand keywords, and `display: none`.
//!
//! Cascade: tag rules < class rules (more classes win; `tag.class` beats
//! `.class`) < inline `style`; among equal specificity the later rule wins.

use std::collections::HashMap;
use std::sync::Arc;

use crate::model::{style, Align};

/// Maximum stylesheet size parsed (bigger sheets are ignored).
pub(crate) const MAX_CSS_BYTES: usize = 2 * 1024 * 1024;

/// The declarations the engine honours, as a delta over the inherited state.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Decls {
    pub style_add: u8,
    pub style_remove: u8,
    pub align: Option<Align>,
    /// `Some(true)` for `display: none`, `Some(false)` for any other display.
    pub hidden: Option<bool>,
}

impl Decls {
    pub(crate) fn is_empty(&self) -> bool {
        *self == Decls::default()
    }

    fn add(&mut self, bits: u8) {
        self.style_add |= bits;
        self.style_remove &= !bits;
    }

    fn remove(&mut self, bits: u8) {
        self.style_remove |= bits;
        self.style_add &= !bits;
    }

    /// Applies `later` on top of `self`: per property, the later value wins.
    pub(crate) fn merge(&mut self, later: &Decls) {
        self.style_add = (self.style_add & !later.style_remove) | later.style_add;
        self.style_remove = (self.style_remove & !later.style_add) | later.style_remove;
        if later.align.is_some() {
            self.align = later.align;
        }
        if later.hidden.is_some() {
            self.hidden = later.hidden;
        }
    }
}

/// `text-align` / HTML `align` values.
pub(crate) fn parse_align(v: &str) -> Option<Align> {
    match v.trim().to_ascii_lowercase().as_str() {
        "left" | "start" => Some(Align::Start),
        "right" | "end" => Some(Align::End),
        "center" | "middle" | "-webkit-center" | "-moz-center" => Some(Align::Center),
        "justify" => Some(Align::Justify),
        _ => None,
    }
}

fn weight_is_bold(v: &str) -> Option<bool> {
    match v {
        "bold" | "bolder" => Some(true),
        "normal" | "lighter" => Some(false),
        n => n.parse::<u32>().ok().map(|w| w >= 600),
    }
}

/// Splits `text` at `sep` outside quotes and parentheses.
fn split_top_level(text: &str, sep: char) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut quote: Option<char> = None;
    let mut start = 0usize;
    for (i, c) in text.char_indices() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '(') => depth += 1,
            (None, ')') => depth = depth.saturating_sub(1),
            (None, c) if c == sep && depth == 0 => {
                out.push(text.get(start..i).unwrap_or_default());
                start = i + c.len_utf8();
            }
            _ => {}
        }
    }
    out.push(text.get(start..).unwrap_or_default());
    out
}

/// Parses a declaration block (`prop: value; …`, also used for `style=""`).
pub(crate) fn parse_declarations(text: &str) -> Decls {
    let mut d = Decls::default();
    for decl in split_top_level(text, ';') {
        let Some((prop, val)) = decl.split_once(':') else {
            continue;
        };
        let prop = prop.trim().to_ascii_lowercase();
        let lower = val.to_ascii_lowercase();
        let val = lower.replace("!important", "");
        let val = val.trim();
        match prop.as_str() {
            "text-align" => {
                if let Some(a) = parse_align(val) {
                    d.align = Some(a);
                }
            }
            "font-weight" => match weight_is_bold(val) {
                Some(true) => d.add(style::BOLD),
                Some(false) => d.remove(style::BOLD),
                None => {}
            },
            "font-style" => {
                if val.starts_with("italic") || val.starts_with("oblique") {
                    d.add(style::ITALIC);
                } else if val == "normal" {
                    d.remove(style::ITALIC);
                }
            }
            "text-decoration" | "text-decoration-line" => {
                if val.contains("underline") {
                    d.add(style::UNDERLINE);
                } else if val == "none" {
                    d.remove(style::UNDERLINE);
                }
            }
            "vertical-align" => match val {
                "super" => d.add(style::SUP),
                "sub" => d.add(style::SUB),
                _ => {}
            },
            "font-family" => {
                if val.contains("monospace") {
                    d.add(style::MONO);
                }
            }
            "font" => {
                for word in val.split(|c: char| c.is_whitespace() || c == ',') {
                    match word.trim_matches(['"', '\'']) {
                        "italic" | "oblique" => d.add(style::ITALIC),
                        w if weight_is_bold(w) == Some(true) => d.add(style::BOLD),
                        "monospace" => d.add(style::MONO),
                        _ => {}
                    }
                }
            }
            "display" => d.hidden = Some(val == "none"),
            _ => {}
        }
    }
    d
}

#[derive(Debug, Clone)]
struct Rule {
    tag: Option<String>,
    classes: Vec<String>,
    specificity: u32,
    decls: Decls,
}

/// A parsed stylesheet, indexed for matching.
#[derive(Debug, Default)]
pub(crate) struct Stylesheet {
    rules: Vec<Rule>,
    /// First class of the selector → rule indices.
    by_class: HashMap<String, Vec<usize>>,
    /// Tag-only rules.
    by_tag: HashMap<String, Vec<usize>>,
}

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '-' || c == '_' || !c.is_ascii()
}

/// `tag`, `.a`, `tag.a.b` → `(tag, classes)`; anything else → `None`.
fn parse_simple_selector(sel: &str) -> Option<(Option<String>, Vec<String>)> {
    let sel = sel.trim();
    if sel.is_empty() {
        return None;
    }
    let mut parts = sel.split('.');
    let tag = parts.next()?;
    let tag = if tag.is_empty() {
        None
    } else if tag.chars().all(is_ident_char) && tag.chars().next()?.is_ascii_alphabetic() {
        Some(tag.to_ascii_lowercase())
    } else {
        return None;
    };
    let mut classes = Vec::new();
    for c in parts {
        if c.is_empty() || !c.chars().all(is_ident_char) {
            return None;
        }
        classes.push(c.to_string());
    }
    if tag.is_none() && classes.is_empty() {
        return None;
    }
    Some((tag, classes))
}

/// Removes `/* … */` comments and the `<!--` / `-->` markers.
fn strip_comments(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(i) = rest.find("/*") {
        out.push_str(rest.get(..i).unwrap_or_default());
        match rest.get(i + 2..).and_then(|r| r.find("*/")) {
            Some(j) => rest = rest.get(i + 2 + j + 2..).unwrap_or_default(),
            None => {
                rest = "";
                break;
            }
        }
    }
    out.push_str(rest);
    out.replace("<!--", " ").replace("-->", " ")
}

/// Byte index just after the block whose `{` is at `open` (or the end).
fn block_end(s: &str, open: usize) -> usize {
    let mut depth = 0usize;
    let mut quote: Option<char> = None;
    for (i, c) in s.get(open..).unwrap_or_default().char_indices() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '{') => depth += 1,
            (None, '}') => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return open + i + 1;
                }
            }
            _ => {}
        }
    }
    s.len()
}

impl Stylesheet {
    /// Parses a stylesheet. Never fails: unsupported constructs are skipped.
    pub(crate) fn parse(css: &str) -> Stylesheet {
        let mut sheet = Stylesheet::default();
        if css.len() > MAX_CSS_BYTES {
            return sheet;
        }
        let css = strip_comments(css);
        let mut pos = 0usize;
        while pos < css.len() {
            let rest = css.get(pos..).unwrap_or_default();
            let trimmed = rest.trim_start();
            pos += rest.len() - trimmed.len();
            if trimmed.is_empty() {
                break;
            }
            if trimmed.starts_with('}') || trimmed.starts_with(';') {
                pos += 1;
                continue;
            }
            let brace = trimmed.find('{');
            if trimmed.starts_with('@') {
                let semi = trimmed.find(';');
                match (brace, semi) {
                    (Some(b), Some(s)) if s < b => pos += s + 1,
                    (Some(b), _) => pos = block_end(&css, pos + b),
                    (None, Some(s)) => pos += s + 1,
                    (None, None) => break,
                }
                continue;
            }
            let Some(b) = brace else { break };
            let open = pos + b;
            let end = block_end(&css, open);
            let selectors = css.get(pos..open).unwrap_or_default();
            let body_end = if css.get(..end).is_some_and(|h| h.ends_with('}')) {
                end - 1
            } else {
                end
            };
            let body = css
                .get(open + 1..body_end.max(open + 1))
                .unwrap_or_default();
            pos = end.max(open + 1);
            let decls = parse_declarations(body);
            if decls.is_empty() {
                continue;
            }
            for sel in selectors.split(',') {
                if let Some((tag, classes)) = parse_simple_selector(sel) {
                    sheet.push(tag, classes, decls);
                }
            }
        }
        sheet
    }

    fn push(&mut self, tag: Option<String>, classes: Vec<String>, decls: Decls) {
        let index = self.rules.len();
        let n = u32::try_from(classes.len()).unwrap_or(255).min(255);
        let specificity = n * 256 + u32::from(tag.is_some());
        match classes.first() {
            Some(c) => self.by_class.entry(c.clone()).or_default().push(index),
            None => {
                if let Some(t) = &tag {
                    self.by_tag.entry(t.clone()).or_default().push(index);
                }
            }
        }
        self.rules.push(Rule {
            tag,
            classes,
            specificity,
            decls,
        });
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    /// Appends `(specificity, sheet, rule, decls)` for every matching rule.
    fn matches(
        &self,
        sheet: usize,
        tag: &str,
        classes: &[&str],
        out: &mut Vec<(u32, usize, usize, Decls)>,
    ) {
        let mut candidates: Vec<usize> = Vec::new();
        if let Some(v) = self.by_tag.get(tag) {
            candidates.extend(v);
        }
        for c in classes {
            if let Some(v) = self.by_class.get(*c) {
                candidates.extend(v);
            }
        }
        if candidates.is_empty() {
            return;
        }
        candidates.sort_unstable();
        candidates.dedup();
        for i in candidates {
            let Some(rule) = self.rules.get(i) else {
                continue;
            };
            if rule.tag.as_deref().is_some_and(|t| t != tag) {
                continue;
            }
            if rule
                .classes
                .iter()
                .all(|rc| classes.iter().any(|c| c == rc))
            {
                out.push((rule.specificity, sheet, i, rule.decls));
            }
        }
    }
}

/// Computes the cascaded declarations of an element from the stylesheets in
/// document order (`class_attr` is the raw `class` attribute).
pub(crate) fn cascade(sheets: &[Arc<Stylesheet>], tag: &str, class_attr: Option<&str>) -> Decls {
    let mut out = Decls::default();
    if sheets.is_empty() {
        return out;
    }
    let classes: Vec<&str> = class_attr
        .map(|c| c.split_ascii_whitespace().collect())
        .unwrap_or_default();
    let mut matched = Vec::new();
    for (si, sheet) in sheets.iter().enumerate() {
        sheet.matches(si, tag, &classes, &mut matched);
    }
    matched.sort_unstable_by_key(|&(spec, sheet, rule, _)| (spec, sheet, rule));
    for (_, _, _, d) in &matched {
        out.merge(d);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decls(css: &str, tag: &str, class: Option<&str>) -> Decls {
        cascade(&[Arc::new(Stylesheet::parse(css))], tag, class)
    }

    #[test]
    fn selectors_and_properties() {
        let css = "/* c */ @import url(x.css); @media screen { p { font-weight: bold } }\
                   @font-face { font-family: X; src: url(a;b) }\
                   .b, h1 { font-weight: 700 } p.i { font-style: italic }\
                   div p { font-weight: bold } a:hover { text-decoration: underline }\
                   .c.d { text-align: center } .hide { display: none } #x { font-weight: bold }\
                   .sup { vertical-align: super } code.m { font-family: \"Courier\", monospace }";
        assert_eq!(decls(css, "p", None), Decls::default());
        assert_eq!(decls(css, "span", Some("b")).style_add, style::BOLD);
        assert_eq!(decls(css, "h1", None).style_add, style::BOLD);
        assert_eq!(decls(css, "p", Some("i")).style_add, style::ITALIC);
        assert_eq!(decls(css, "span", Some("i")), Decls::default());
        assert_eq!(decls(css, "a", None), Decls::default());
        assert_eq!(decls(css, "p", Some("c")).align, None);
        assert_eq!(decls(css, "p", Some("d  c")).align, Some(Align::Center));
        assert_eq!(decls(css, "div", Some("hide")).hidden, Some(true));
        assert_eq!(decls(css, "span", Some("sup")).style_add, style::SUP);
        assert_eq!(decls(css, "code", Some("m")).style_add, style::MONO);
    }

    #[test]
    fn specificity_and_order() {
        let css = ".x { font-weight: bold } p { font-weight: normal; font-style: italic }\
                   p.x { font-style: normal } .x { font-style: italic }";
        let d = decls(css, "p", Some("x"));
        // .x beats p for weight; p.x (class+tag) beats the later .x for style.
        assert_eq!(d.style_add, style::BOLD);
        assert_eq!(d.style_remove, style::ITALIC);
        let d = decls(
            ".a { text-align: left } .a { text-align: right }",
            "p",
            Some("a"),
        );
        assert_eq!(d.align, Some(Align::End));
    }

    #[test]
    fn garbage_never_panics() {
        for css in [
            "{",
            "}",
            "@media {",
            "p {",
            "p { x: }",
            ".{}",
            "p..a{font-weight:bold}",
            "/* unterminated",
            "a{b{c}}d{font-style:italic}",
            "\u{e9}.\u{e9}{font-weight:bold}",
        ] {
            let _ = decls(css, "p", Some("a"));
        }
        assert_eq!(
            decls("a{b{c}}p{font-style:italic}", "p", None).style_add,
            style::ITALIC
        );
        assert_eq!(
            decls("p { font-weight: bold", "p", None).style_add,
            style::BOLD
        );
    }
}
