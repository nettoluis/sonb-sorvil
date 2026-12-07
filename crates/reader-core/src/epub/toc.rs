//! Table of contents: EPUB3 navigation document and EPUB2 NCX.
//! Both return `(title, level, href)` with `href` relative to the TOC document;
//! entries without a target inherit the target of their first descendant.

use crate::epub::container::xml_options;
use crate::html::{tokenize, Attrs, HtmlSink};
use crate::util::collapse_ws;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NavEntry {
    pub title: String,
    pub level: u8,
    pub href: Option<String>,
}

struct OpenLi {
    level: u8,
    title: String,
    href: Option<String>,
    emitted: bool,
}

#[derive(Default)]
struct NavSink {
    /// Entries of every `<nav>` element, with whether it is `epub:type="toc"`.
    navs: Vec<(bool, Vec<NavEntry>)>,
    nav_depth: usize,
    ol_depth: u8,
    lis: Vec<OpenLi>,
}

impl NavSink {
    fn emit_top(&mut self) {
        let Some(li) = self.lis.last_mut() else {
            return;
        };
        if li.emitted {
            return;
        }
        li.emitted = true;
        let entry = NavEntry {
            title: collapse_ws(&li.title),
            level: li.level.max(1),
            href: li.href.clone(),
        };
        if let Some((_, entries)) = self.navs.last_mut() {
            entries.push(entry);
        }
    }
}

impl HtmlSink for NavSink {
    fn start(&mut self, name: &str, attrs: &Attrs, self_closing: bool) {
        if self_closing && name != "a" {
            return;
        }
        match name {
            "nav" => {
                if self.nav_depth == 0 {
                    let is_toc = attrs
                        .get("epub:type")
                        .is_some_and(|t| t.split_whitespace().any(|w| w == "toc"));
                    self.navs.push((is_toc, Vec::new()));
                    self.ol_depth = 0;
                    self.lis.clear();
                }
                self.nav_depth += 1;
            }
            _ if self.nav_depth == 0 => {}
            "ol" | "ul" => {
                self.emit_top();
                self.ol_depth = self.ol_depth.saturating_add(1);
            }
            "li" => self.lis.push(OpenLi {
                level: self.ol_depth,
                title: String::new(),
                href: None,
                emitted: false,
            }),
            "a" => {
                if let (Some(li), Some(href)) = (self.lis.last_mut(), attrs.get("href")) {
                    if li.href.is_none() && !li.emitted {
                        li.href = Some(href.to_string());
                    }
                }
            }
            _ => {}
        }
    }

    fn end(&mut self, name: &str) {
        match name {
            "nav" if self.nav_depth > 0 => {
                self.nav_depth -= 1;
                if self.nav_depth == 0 {
                    while !self.lis.is_empty() {
                        self.emit_top();
                        self.lis.pop();
                    }
                }
            }
            _ if self.nav_depth == 0 => {}
            "ol" | "ul" => self.ol_depth = self.ol_depth.saturating_sub(1),
            "li" => {
                self.emit_top();
                self.lis.pop();
            }
            _ => {}
        }
    }

    fn text(&mut self, text: &str) {
        if self.nav_depth == 0 {
            return;
        }
        if let Some(li) = self.lis.last_mut() {
            if !li.emitted {
                li.title.push_str(text);
            }
        }
    }
}

/// Fills missing hrefs from the next entry (the first descendant) and drops
/// entries that end up without a target or a title.
fn inherit_targets(mut entries: Vec<NavEntry>) -> Vec<NavEntry> {
    for i in (0..entries.len()).rev() {
        if entries.get(i).is_some_and(|e| e.href.is_none()) {
            let level = entries.get(i).map_or(0, |e| e.level);
            let next = entries
                .get(i + 1)
                .filter(|n| n.level > level)
                .and_then(|n| n.href.clone());
            if let Some(e) = entries.get_mut(i) {
                e.href = next;
            }
        }
    }
    entries.retain(|e| e.href.is_some() && !e.title.is_empty());
    entries
}

/// Parses an EPUB3 navigation document (`epub:type="toc"` nav, else the first nav).
pub(crate) fn parse_nav(xhtml: &str) -> Vec<NavEntry> {
    let mut sink = NavSink::default();
    tokenize(xhtml, &mut sink);
    let navs = std::mem::take(&mut sink.navs);
    let chosen = navs
        .iter()
        .position(|(is_toc, _)| *is_toc)
        .or(if navs.is_empty() { None } else { Some(0) });
    match chosen.and_then(|i| navs.into_iter().nth(i)) {
        Some((_, entries)) => inherit_targets(entries),
        None => Vec::new(),
    }
}

/// Parses an EPUB2 NCX `navMap`.
pub(crate) fn parse_ncx(xml: &str) -> Vec<NavEntry> {
    let Ok(doc) = roxmltree::Document::parse_with_options(xml, xml_options()) else {
        return Vec::new();
    };
    let Some(nav_map) = doc
        .descendants()
        .find(|n| n.is_element() && n.tag_name().name() == "navMap")
    else {
        return Vec::new();
    };
    let is_nav_point = |n: &roxmltree::Node| n.is_element() && n.tag_name().name() == "navPoint";
    let mut out = Vec::new();
    // Explicit stack: (node, level), children pushed in reverse for pre-order.
    let mut stack: Vec<(roxmltree::Node, u8)> = nav_map
        .children()
        .filter(is_nav_point)
        .map(|n| (n, 1u8))
        .collect();
    stack.reverse();
    while let Some((point, level)) = stack.pop() {
        let title = point
            .children()
            .find(|n| n.is_element() && n.tag_name().name() == "navLabel")
            .and_then(|label| {
                label
                    .descendants()
                    .find(|n| n.is_element() && n.tag_name().name() == "text")
            })
            .map(|t| {
                let raw: String = t
                    .descendants()
                    .filter(|d| d.is_text())
                    .filter_map(|d| d.text())
                    .collect();
                collapse_ws(&raw)
            })
            .unwrap_or_default();
        let href = point
            .children()
            .find(|n| n.is_element() && n.tag_name().name() == "content")
            .and_then(|c| c.attribute("src"))
            .map(str::to_string);
        out.push(NavEntry { title, level, href });
        let mut children: Vec<_> = point
            .children()
            .filter(is_nav_point)
            .map(|n| (n, level.saturating_add(1)))
            .collect();
        children.reverse();
        stack.extend(children);
    }
    inherit_targets(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nav_levels_and_span_headings() {
        let nav = r##"<html><body>
            <nav epub:type="landmarks"><ol><li><a href="x.xhtml">L</a></li></ol></nav>
            <nav epub:type="toc"><h1>Contents</h1><ol>
              <li><a href="c1.xhtml">One</a>
                <ol><li><a href="c1.xhtml#s1">One &amp; a half</a></li></ol></li>
              <li><span>Part</span><ol><li><a href="c2.xhtml">Two</a></li></ol></li>
            </ol></nav></body></html>"##;
        let e = parse_nav(nav);
        let got: Vec<(&str, u8, &str)> = e
            .iter()
            .map(|e| (e.title.as_str(), e.level, e.href.as_deref().unwrap()))
            .collect();
        assert_eq!(
            got,
            vec![
                ("One", 1, "c1.xhtml"),
                ("One & a half", 2, "c1.xhtml#s1"),
                ("Part", 1, "c2.xhtml"),
                ("Two", 2, "c2.xhtml"),
            ]
        );
    }
}
