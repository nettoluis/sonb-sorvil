//! (X)HTML → [`Block`] normalizer.
//!
//! Uses html5ever's *tokenizer* (not the tree builder) and a small, lenient tree
//! construction of our own. Reasons: XHTML self-closing tags (`<a id="x"/>`,
//! `<title/>`) behave as in XML, memory stays flat (no DOM), and nesting depth is
//! bounded by [`MAX_DEPTH`] without recursion. The same normalizer serves EPUB,
//! MOBI6 and KF8. Author CSS is honoured through [`crate::css`].

use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::Arc;

use html5ever::tendril::StrTendril;
use html5ever::tokenizer::states::RawKind;
use html5ever::tokenizer::{
    BufferQueue, TagKind, Token, TokenSink, TokenSinkResult, Tokenizer, TokenizerOpts,
};

use crate::css::{self, Decls, Stylesheet};
use crate::model::{style, Align, Block, Span};
use crate::util::{collapse_ws, is_html_ws, to_u32};

/// Maximum element nesting tracked; deeper elements are treated as transparent.
pub(crate) const MAX_DEPTH: usize = 256;

/// The attributes of a tag that the engine cares about (names are lowercased local
/// names, prefixes kept: `xlink:href`, `epub:type`).
#[derive(Debug, Default, Clone)]
pub(crate) struct Attrs {
    items: Vec<(String, String)>,
}

const KEPT_ATTRS: &[&str] = &[
    "id",
    "name",
    "href",
    "src",
    "alt",
    "style",
    "align",
    "filepos",
    "recindex",
    "xlink:href",
    "epub:type",
    "type",
    "title",
    "class",
    "rel",
];

impl Attrs {
    pub(crate) fn get(&self, name: &str) -> Option<&str> {
        self.items
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }
}

/// Receiver of a flat start/end/text event stream.
pub(crate) trait HtmlSink {
    fn start(&mut self, name: &str, attrs: &Attrs, self_closing: bool);
    fn end(&mut self, name: &str);
    fn text(&mut self, text: &str);
}

/// Strips a namespace prefix from a tag name (`svg:image` → `image`).
fn local(name: &str) -> &str {
    match name.rfind(':') {
        Some(i) => name.get(i + 1..).unwrap_or(name),
        None => name,
    }
}

struct Driver<'a> {
    sink: RefCell<&'a mut dyn HtmlSink>,
}

impl TokenSink for Driver<'_> {
    type Handle = ();

    fn process_token(&self, token: Token, _line: u64) -> TokenSinkResult<()> {
        match token {
            Token::TagToken(tag) => {
                let name = local(&tag.name);
                match tag.kind {
                    TagKind::StartTag => {
                        let mut attrs = Attrs::default();
                        for a in &tag.attrs {
                            let key: &str = &a.name.local;
                            if KEPT_ATTRS.contains(&key) {
                                attrs.items.push((key.to_string(), a.value.to_string()));
                            }
                        }
                        self.sink.borrow_mut().start(name, &attrs, tag.self_closing);
                        if !tag.self_closing {
                            match name {
                                "script" => return TokenSinkResult::RawData(RawKind::ScriptData),
                                "style" | "xmp" | "iframe" | "noembed" | "noframes" => {
                                    return TokenSinkResult::RawData(RawKind::Rawtext)
                                }
                                "title" | "textarea" => {
                                    return TokenSinkResult::RawData(RawKind::Rcdata)
                                }
                                "plaintext" => return TokenSinkResult::Plaintext,
                                _ => {}
                            }
                        }
                    }
                    TagKind::EndTag => self.sink.borrow_mut().end(name),
                }
            }
            Token::CharacterTokens(text) => self.sink.borrow_mut().text(&text),
            _ => {}
        }
        TokenSinkResult::Continue
    }
}

/// Runs the HTML tokenizer over `src`, feeding `sink`.
pub(crate) fn tokenize(src: &str, sink: &mut dyn HtmlSink) {
    let driver = Driver {
        sink: RefCell::new(sink),
    };
    let tokenizer = Tokenizer::new(driver, TokenizerOpts::default());
    let input = BufferQueue::default();
    input.push_back(StrTendril::from_slice(src));
    let _ = tokenizer.feed(&input);
    tokenizer.end();
}

/// Resolves links and images for one chapter.
pub(crate) trait Resolver {
    /// Final link for an `<a>` element (internal `sorvil://` or external), if any.
    fn link(&self, attrs: &Attrs) -> Option<String>;
    /// Resource id for `<img>` / svg `<image>`, if it can be resolved.
    fn image(&self, attrs: &Attrs) -> Option<String>;
    /// Parsed stylesheet referenced by `<link rel="stylesheet" href>` (sources
    /// cache them per book). Formats without CSS keep the default.
    fn stylesheet(&self, _href: &str) -> Option<Arc<Stylesheet>> {
        None
    }
}

/// Normalized content of one chapter (before sectioning).
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Chapter {
    pub blocks: Vec<Block>,
    /// `(id, block index within the chapter)`.
    pub anchors: Vec<(String, u32)>,
}

/// Parses and normalizes one (X)HTML document.
pub(crate) fn normalize(src: &str, resolver: &dyn Resolver) -> Chapter {
    let mut n = Normalizer::new(resolver);
    tokenize(src, &mut n);
    n.finish()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    P,
    Heading(u8),
    Li,
    List(bool),
    Quote,
    Pre,
    Dl,
    Dt,
    Dd,
    Table,
    Tr,
    Td,
    Body,
    Head,
    Generic,
    Skip,
    Svg,
    Inline(u8),
    Anchor,
    Br,
    Img,
    Hr,
    Void,
}

impl Kind {
    fn is_block(self) -> bool {
        matches!(
            self,
            Kind::P
                | Kind::Heading(_)
                | Kind::Li
                | Kind::List(_)
                | Kind::Quote
                | Kind::Pre
                | Kind::Dl
                | Kind::Dt
                | Kind::Dd
                | Kind::Table
                | Kind::Tr
                | Kind::Td
                | Kind::Body
                | Kind::Generic
        )
    }

    fn is_void(self) -> bool {
        matches!(self, Kind::Br | Kind::Img | Kind::Hr | Kind::Void)
    }
}

fn classify(name: &str) -> Kind {
    match name {
        "head" => Kind::Head,
        "script" | "style" | "title" | "template" | "textarea" | "select" | "noembed"
        | "noframes" | "iframe" | "object" | "audio" | "video" | "canvas" | "map" | "rp"
        | "button" | "datalist" => Kind::Skip,
        "br" => Kind::Br,
        "img" | "image" => Kind::Img,
        "hr" => Kind::Hr,
        "wbr" | "meta" | "link" | "input" | "area" | "base" | "col" | "embed" | "param"
        | "source" | "track" | "keygen" | "basefont" | "bgsound" | "frame" | "spacer" => Kind::Void,
        "svg" => Kind::Svg,
        "p" => Kind::P,
        "h1" => Kind::Heading(1),
        "h2" => Kind::Heading(2),
        "h3" => Kind::Heading(3),
        "h4" => Kind::Heading(4),
        "h5" => Kind::Heading(5),
        "h6" => Kind::Heading(6),
        "li" => Kind::Li,
        "ul" | "menu" | "dir" => Kind::List(false),
        "ol" => Kind::List(true),
        "blockquote" => Kind::Quote,
        "pre" | "listing" | "xmp" | "plaintext" => Kind::Pre,
        "dl" => Kind::Dl,
        "dt" => Kind::Dt,
        "dd" => Kind::Dd,
        "table" => Kind::Table,
        "tr" => Kind::Tr,
        "td" | "th" => Kind::Td,
        "body" => Kind::Body,
        "div" | "section" | "article" | "aside" | "header" | "footer" | "nav" | "figure"
        | "figcaption" | "main" | "address" | "center" | "html" | "hgroup" | "details"
        | "summary" | "fieldset" | "legend" | "form" | "caption" | "thead" | "tbody" | "tfoot"
        | "colgroup" | "pagebreak" | "noscript" | "frameset" => Kind::Generic,
        "b" | "strong" => Kind::Inline(style::BOLD),
        "i" | "em" | "cite" | "dfn" | "var" => Kind::Inline(style::ITALIC),
        "u" | "ins" => Kind::Inline(style::UNDERLINE),
        "code" | "tt" | "kbd" | "samp" => Kind::Inline(style::MONO),
        "sup" => Kind::Inline(style::SUP),
        "sub" => Kind::Inline(style::SUB),
        "a" => Kind::Anchor,
        _ => Kind::Inline(0),
    }
}

/// What an element contributes to the inherited context.
#[derive(Debug, Clone, Default)]
struct Spec {
    style_add: u8,
    style_remove: u8,
    link: Option<usize>,
    align: Option<Align>,
    skip: bool,
    svg: bool,
    pre: bool,
    quote: bool,
    list: Option<bool>,
    heading: u8,
    li: bool,
}

/// Effective inherited state at a point of the document.
#[derive(Debug, Clone, Default)]
struct Ctx {
    style: u8,
    link: Option<usize>,
    align: Align,
    skip: bool,
    svg: bool,
    pre: bool,
    quote_depth: u8,
    list_depth: u8,
    ordered: bool,
    heading: u8,
    /// Stack index of the innermost open `<li>`.
    li: Option<usize>,
}

#[derive(Debug)]
struct Frame {
    name: String,
    kind: Kind,
    spec: Spec,
    ctx: Ctx,
    li_used: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BKind {
    Para(Align),
    Heading(u8),
    Quote,
    Li(bool, u8),
    Pre,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Last {
    Start,
    Space,
    Newline,
    Char,
}

#[derive(Debug)]
struct Builder {
    kind: BKind,
    spans: Vec<Span>,
    pre: String,
    last: Last,
}

struct Normalizer<'r> {
    resolver: &'r dyn Resolver,
    blocks: Vec<Block>,
    anchors: Vec<(String, u32)>,
    seen_ids: HashSet<String>,
    stack: Vec<Frame>,
    links: Vec<String>,
    builder: Option<Builder>,
    strip_pre_newline: bool,
    default_ctx: Ctx,
    /// Stylesheets in document order (`<link>` and `<style>`).
    sheets: Vec<Arc<Stylesheet>>,
    /// Text of the `<style>` element being read.
    style_buf: Option<String>,
}

/// Maximum `<style>` text collected per element.
const MAX_STYLE_TEXT: usize = css::MAX_CSS_BYTES;

/// True for `<link rel="stylesheet">` (or a `text/css` link without `rel`).
fn is_stylesheet_link(attrs: &Attrs) -> bool {
    match attrs.get("rel") {
        Some(rel) => {
            let rel = rel.to_ascii_lowercase();
            let mut tokens = rel.split_ascii_whitespace();
            tokens.clone().any(|t| t == "stylesheet") && !tokens.any(|t| t == "alternate")
        }
        None => attrs
            .get("type")
            .is_some_and(|t| t.trim().eq_ignore_ascii_case("text/css")),
    }
}

/// Applies cascaded CSS declarations to an element's spec.
fn apply_decls(d: &Decls, spec: &mut Spec) {
    spec.style_add = (spec.style_add & !d.style_remove) | d.style_add;
    spec.style_remove = (spec.style_remove & !d.style_add) | d.style_remove;
    if let Some(a) = d.align {
        spec.align = Some(a);
    }
    if d.hidden == Some(true) {
        spec.skip = true;
    }
}

fn is_blank(c: char) -> bool {
    c.is_whitespace() || matches!(c, '\u{200B}' | '\u{FEFF}' | '\u{2060}')
}

/// Trims leading/trailing whitespace across spans and drops empty spans.
/// Returns an empty vector when the text is blank.
fn finalize_spans(mut spans: Vec<Span>) -> Vec<Span> {
    while let Some(last) = spans.last_mut() {
        let trimmed_len = last.text.trim_end_matches([' ', '\n']).len();
        if trimmed_len == 0 {
            spans.pop();
        } else {
            last.text.truncate(trimmed_len);
            break;
        }
    }
    let mut start = 0;
    while let Some(first) = spans.get_mut(start) {
        let trimmed = first.text.trim_start_matches([' ', '\n']);
        if trimmed.is_empty() {
            start += 1;
        } else {
            if trimmed.len() != first.text.len() {
                first.text = trimmed.to_string();
            }
            break;
        }
    }
    if start > 0 {
        spans.drain(..start.min(spans.len()));
    }
    if spans.iter().all(|s| s.text.chars().all(is_blank)) {
        spans.clear();
    }
    spans
}

impl<'r> Normalizer<'r> {
    fn new(resolver: &'r dyn Resolver) -> Self {
        Normalizer {
            resolver,
            blocks: Vec::new(),
            anchors: Vec::new(),
            seen_ids: HashSet::new(),
            stack: Vec::new(),
            links: Vec::new(),
            builder: None,
            strip_pre_newline: false,
            default_ctx: Ctx::default(),
            sheets: Vec::new(),
            style_buf: None,
        }
    }

    fn ctx(&self) -> &Ctx {
        self.stack.last().map_or(&self.default_ctx, |f| &f.ctx)
    }

    fn derive(parent: &Ctx, spec: &Spec, index: usize) -> Ctx {
        let mut ctx = parent.clone();
        ctx.style = (parent.style | spec.style_add) & !spec.style_remove;
        if spec.link.is_some() {
            ctx.link = spec.link;
        }
        if let Some(a) = spec.align {
            ctx.align = a;
        }
        ctx.skip |= spec.skip;
        ctx.svg |= spec.svg;
        ctx.pre |= spec.pre;
        if spec.quote {
            ctx.quote_depth = ctx.quote_depth.saturating_add(1);
        }
        if let Some(ordered) = spec.list {
            ctx.list_depth = ctx.list_depth.saturating_add(1);
            ctx.ordered = ordered;
            ctx.li = None;
        }
        if spec.heading > 0 {
            ctx.heading = spec.heading;
        }
        if spec.li {
            ctx.li = Some(index);
        }
        ctx
    }

    fn push(&mut self, name: &str, kind: Kind, spec: Spec) {
        if self.stack.len() >= MAX_DEPTH {
            return;
        }
        let index = self.stack.len();
        let ctx = Self::derive(self.ctx(), &spec, index);
        self.stack.push(Frame {
            name: name.to_string(),
            kind,
            spec,
            ctx,
            li_used: false,
        });
    }

    /// Recomputes inherited contexts from `from` upward (after removing a frame).
    fn rederive_from(&mut self, from: usize) {
        for i in from..self.stack.len() {
            let parent = match i.checked_sub(1).and_then(|p| self.stack.get(p)) {
                Some(f) => f.ctx.clone(),
                None => Ctx::default(),
            };
            if let Some(frame) = self.stack.get_mut(i) {
                frame.ctx = Self::derive(&parent, &frame.spec, i);
            }
        }
    }

    fn record_ids(&mut self, attrs: &Attrs, include_name: bool) {
        if self.ctx().skip {
            return;
        }
        let index = to_u32(self.blocks.len());
        let keys: &[&str] = if include_name {
            &["id", "name"]
        } else {
            &["id"]
        };
        for key in keys {
            if let Some(v) = attrs.get(key) {
                let v = v.trim();
                if !v.is_empty() && self.seen_ids.insert(v.to_string()) {
                    self.anchors.push((v.to_string(), index));
                }
            }
        }
    }

    /// Pops the topmost frame whose kind is in `targets`, unless a frame of a
    /// `boundaries` kind is found first.
    fn close_open(&mut self, targets: &[Kind], boundaries: &[Kind]) {
        let mut found = None;
        for (i, f) in self.stack.iter().enumerate().rev() {
            if targets.contains(&f.kind) {
                found = Some(i);
                break;
            }
            if boundaries.contains(&f.kind) {
                break;
            }
        }
        if let Some(i) = found {
            self.flush();
            self.stack.truncate(i);
        }
    }

    fn implicit_closes(&mut self, kind: Kind) {
        const P_SCOPE: &[Kind] = &[
            Kind::Table,
            Kind::Td,
            Kind::Li,
            Kind::Dt,
            Kind::Dd,
            Kind::Svg,
        ];
        self.close_open(&[Kind::P], P_SCOPE);
        match kind {
            Kind::Heading(_) => {
                if matches!(self.stack.last().map(|f| f.kind), Some(Kind::Heading(_))) {
                    self.flush();
                    self.stack.pop();
                }
            }
            Kind::Li => self.close_open(
                &[Kind::Li],
                &[Kind::List(true), Kind::List(false), Kind::Table, Kind::Td],
            ),
            Kind::Dt | Kind::Dd => {
                self.close_open(&[Kind::Dt, Kind::Dd], &[Kind::Dl, Kind::Table, Kind::Td])
            }
            Kind::Td => self.close_open(&[Kind::Td], &[Kind::Tr, Kind::Table]),
            Kind::Tr => self.close_open(&[Kind::Tr], &[Kind::Table]),
            _ => {}
        }
    }

    /// Author styles of an element: stylesheet rules, then inline `style`.
    fn author_decls(&self, name: &str, attrs: &Attrs) -> Decls {
        let mut d = css::cascade(&self.sheets, name, attrs.get("class"));
        if let Some(inline) = attrs.get("style") {
            d.merge(&css::parse_declarations(inline));
        }
        d
    }

    /// True if CSS hides the element (`display: none`).
    fn css_hidden(&self, name: &str, attrs: &Attrs) -> bool {
        (!self.sheets.is_empty() || attrs.get("style").is_some())
            && self.author_decls(name, attrs).hidden == Some(true)
    }

    fn element_spec(&mut self, name: &str, kind: Kind, attrs: &Attrs) -> Spec {
        let mut spec = Spec::default();
        match kind {
            Kind::Inline(bits) => spec.style_add = bits,
            Kind::Heading(level) => spec.heading = level,
            Kind::Li => spec.li = true,
            Kind::List(ordered) => spec.list = Some(ordered),
            Kind::Quote => spec.quote = true,
            Kind::Pre => spec.pre = true,
            Kind::Skip | Kind::Head => spec.skip = true,
            Kind::Svg => spec.svg = true,
            Kind::Anchor if !self.ctx().skip => {
                if let Some(link) = self.resolver.link(attrs) {
                    self.links.push(link);
                    spec.link = Some(self.links.len() - 1);
                }
            }
            _ => {}
        }
        if let Some(a) = attrs.get("align").and_then(css::parse_align) {
            spec.align = Some(a);
        }
        if !self.sheets.is_empty() || attrs.get("style").is_some() {
            apply_decls(&self.author_decls(name, attrs), &mut spec);
        }
        spec
    }

    fn current_link(&self) -> Option<String> {
        self.ctx().link.and_then(|i| self.links.get(i).cloned())
    }

    fn ensure_builder(&mut self) {
        if self.builder.is_some() {
            return;
        }
        let ctx = self.ctx().clone();
        let kind = if ctx.pre {
            BKind::Pre
        } else if ctx.heading > 0 {
            BKind::Heading(ctx.heading)
        } else if let Some(frame) = ctx
            .li
            .and_then(|i| self.stack.get_mut(i))
            .filter(|f| !f.li_used)
        {
            frame.li_used = true;
            BKind::Li(ctx.ordered, ctx.list_depth.saturating_sub(1))
        } else if ctx.quote_depth > 0 {
            BKind::Quote
        } else {
            BKind::Para(ctx.align)
        };
        self.builder = Some(Builder {
            kind,
            spans: Vec::new(),
            pre: String::new(),
            last: Last::Start,
        });
    }

    fn push_span_text(&mut self, text: &str, newline: bool) {
        if text.is_empty() {
            return;
        }
        let style = self.ctx().style;
        let link = self.current_link();
        let Some(b) = self.builder.as_mut() else {
            return;
        };
        if newline {
            if let Some(last) = b.spans.last_mut() {
                let keep = last.text.trim_end_matches(' ').len();
                last.text.truncate(keep);
                if last.text.is_empty() {
                    b.spans.pop();
                }
            }
        }
        match b.spans.last_mut() {
            Some(last) if last.style == style && last.link == link => last.text.push_str(text),
            _ => b.spans.push(Span {
                text: text.to_string(),
                style,
                link,
            }),
        }
    }

    fn flush(&mut self) {
        let Some(b) = self.builder.take() else {
            return;
        };
        let block = match b.kind {
            BKind::Pre => {
                let text = b.pre.trim_end_matches(['\n', ' ', '\t']).to_string();
                if text.chars().all(is_blank) {
                    return;
                }
                Block::Pre { text }
            }
            kind => {
                let spans = finalize_spans(b.spans);
                if spans.is_empty() {
                    return;
                }
                match kind {
                    BKind::Para(align) => Block::Paragraph { spans, align },
                    BKind::Heading(level) => Block::Heading { level, spans },
                    BKind::Quote => Block::Quote { spans },
                    BKind::Li(ordered, depth) => Block::ListItem {
                        ordered,
                        depth,
                        spans,
                    },
                    BKind::Pre => return,
                }
            }
        };
        self.blocks.push(block);
    }

    fn line_break(&mut self) {
        let ctx = self.ctx();
        if ctx.skip || ctx.svg {
            return;
        }
        if ctx.pre {
            self.ensure_pre_builder();
            if let Some(b) = self.builder.as_mut() {
                b.pre.push('\n');
            }
            return;
        }
        if matches!(self.builder.as_ref().map(|b| b.kind), Some(BKind::Pre)) {
            self.flush();
        }
        self.ensure_builder();
        self.push_span_text("\n", true);
        if let Some(b) = self.builder.as_mut() {
            b.last = Last::Newline;
        }
    }

    fn ensure_pre_builder(&mut self) {
        if !matches!(
            self.builder.as_ref().map(|b| b.kind),
            Some(BKind::Pre) | None
        ) {
            self.flush();
        }
        self.ensure_builder();
    }

    fn image(&mut self, name: &str, attrs: &Attrs) {
        if self.ctx().skip || self.css_hidden(name, attrs) {
            return;
        }
        let Some(resource_id) = self.resolver.image(attrs) else {
            return;
        };
        let alt = attrs.get("alt").map(collapse_ws).filter(|a| !a.is_empty());
        self.flush();
        self.record_ids(attrs, false);
        self.blocks.push(Block::Image { resource_id, alt });
    }

    fn finish(mut self) -> Chapter {
        self.flush();
        let last = to_u32(self.blocks.len().saturating_sub(1));
        let mut anchors = self.anchors;
        for (_, idx) in &mut anchors {
            if *idx > last {
                *idx = last;
            }
        }
        Chapter {
            blocks: self.blocks,
            anchors,
        }
    }
}

impl HtmlSink for Normalizer<'_> {
    fn start(&mut self, name: &str, attrs: &Attrs, self_closing: bool) {
        let kind = classify(name);
        match name {
            "link" if is_stylesheet_link(attrs) => {
                if let Some(sheet) = attrs.get("href").and_then(|h| self.resolver.stylesheet(h)) {
                    if !sheet.is_empty() {
                        self.sheets.push(sheet);
                    }
                }
            }
            "style" if !self_closing => self.style_buf = Some(String::new()),
            _ => {}
        }
        if kind == Kind::Body {
            if let Some(i) = self.stack.iter().rposition(|f| f.kind == Kind::Head) {
                self.stack.truncate(i);
            }
        }
        if self.ctx().skip {
            if !self_closing && !kind.is_void() {
                self.push(name, Kind::Skip, Spec::default());
            }
            return;
        }
        match kind {
            Kind::Br => self.line_break(),
            Kind::Img => self.image(name, attrs),
            Kind::Hr => {
                if self.ctx().svg || self.css_hidden(name, attrs) {
                    return;
                }
                self.implicit_closes(kind);
                self.flush();
                self.record_ids(attrs, false);
                self.blocks.push(Block::Separator);
            }
            Kind::Void => {}
            k if k.is_block() => {
                self.implicit_closes(k);
                self.flush();
                self.record_ids(attrs, false);
                if !self_closing {
                    let spec = self.element_spec(name, k, attrs);
                    if spec.pre {
                        self.strip_pre_newline = true;
                    }
                    self.push(name, k, spec);
                }
            }
            k => {
                self.record_ids(attrs, k == Kind::Anchor);
                if !self_closing {
                    let spec = self.element_spec(name, k, attrs);
                    self.push(name, k, spec);
                }
            }
        }
    }

    fn end(&mut self, name: &str) {
        if name == "style" {
            if let Some(text) = self.style_buf.take() {
                let sheet = Stylesheet::parse(&text);
                if !sheet.is_empty() {
                    self.sheets.push(Arc::new(sheet));
                }
            }
        }
        let kind = classify(name);
        if kind.is_void() {
            return;
        }
        let Some(i) = self.stack.iter().rposition(|f| f.name == name) else {
            return;
        };
        let target_kind = self.stack.get(i).map_or(Kind::Generic, |f| f.kind);
        let blocks_above = self
            .stack
            .get(i + 1..)
            .is_some_and(|above| above.iter().any(|f| f.kind.is_block()));
        if matches!(target_kind, Kind::Inline(_) | Kind::Anchor) && blocks_above {
            // Mis-nested inline end tag (`<b><p>x</b>`): drop only that element.
            self.stack.remove(i);
            self.rederive_from(i);
            return;
        }
        if target_kind.is_block() || blocks_above {
            self.flush();
        }
        self.stack.truncate(i);
    }

    fn text(&mut self, text: &str) {
        if let Some(buf) = self.style_buf.as_mut() {
            if buf.len() + text.len() <= MAX_STYLE_TEXT {
                buf.push_str(text);
            }
            return;
        }
        let ctx = self.ctx();
        if ctx.skip || ctx.svg {
            return;
        }
        if ctx.pre {
            self.ensure_pre_builder();
            let mut t = text;
            if self.strip_pre_newline {
                t = t.strip_prefix('\n').unwrap_or(t);
            }
            self.strip_pre_newline = false;
            if let Some(b) = self.builder.as_mut() {
                b.pre.extend(
                    t.chars()
                        .filter(|&c| !c.is_control() || c == '\n' || c == '\t'),
                );
            }
            return;
        }
        if matches!(self.builder.as_ref().map(|b| b.kind), Some(BKind::Pre)) {
            self.flush();
        }
        if self.builder.is_none() && text.chars().all(|c| is_html_ws(c) || c.is_control()) {
            return;
        }
        self.ensure_builder();
        let mut last = self.builder.as_ref().map_or(Last::Start, |b| b.last);
        let mut buf = String::with_capacity(text.len());
        for c in text.chars() {
            if is_html_ws(c) {
                if last == Last::Char {
                    buf.push(' ');
                    last = Last::Space;
                }
            } else if !c.is_control() {
                buf.push(c);
                last = Last::Char;
            }
        }
        self.push_span_text(&buf, false);
        if let Some(b) = self.builder.as_mut() {
            b.last = last;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestResolver;
    impl Resolver for TestResolver {
        fn link(&self, attrs: &Attrs) -> Option<String> {
            attrs.get("href").map(str::to_string)
        }
        fn image(&self, attrs: &Attrs) -> Option<String> {
            attrs
                .get("src")
                .or_else(|| attrs.get("xlink:href"))
                .map(str::to_string)
        }
    }

    fn norm(s: &str) -> Chapter {
        normalize(s, &TestResolver)
    }

    fn texts(c: &Chapter) -> Vec<String> {
        c.blocks.iter().map(Block::plain_text).collect()
    }

    #[test]
    fn collapses_whitespace_and_drops_empty() {
        let c = norm("<p>  a \n\t b  </p><p> </p><p>&#160;</p><div>\n</div>");
        assert_eq!(texts(&c), vec!["a b"]);
    }

    #[test]
    fn br_becomes_newline() {
        let c = norm("<p>one <br/> two<br></br>three</p>");
        assert_eq!(texts(&c), vec!["one\ntwo\nthree"]);
    }

    #[test]
    fn div_only_with_direct_text() {
        let c = norm("<div><p>a</p>b<p>c</p></div>");
        assert_eq!(texts(&c), vec!["a", "b", "c"]);
    }

    #[test]
    fn xhtml_self_closing_does_not_swallow() {
        let c = norm("<head><title/></head><body><a id=\"x\"/><p>Text</p></body>");
        assert_eq!(texts(&c), vec!["Text"]);
        assert_eq!(c.anchors, vec![("x".to_string(), 0)]);
    }

    #[test]
    fn styles_and_spans() {
        let c = norm("<p>a <b>b <i>c</i></b> <a href=\"http://x\">d</a></p>");
        let Block::Paragraph { spans, .. } = &c.blocks[0] else {
            panic!()
        };
        let got: Vec<(&str, u8, Option<&str>)> = spans
            .iter()
            .map(|s| (s.text.as_str(), s.style, s.link.as_deref()))
            .collect();
        assert_eq!(
            got,
            vec![
                ("a ", 0, None),
                ("b ", 1, None),
                ("c", 3, None),
                (" ", 0, None),
                ("d", 0, Some("http://x"))
            ]
        );
    }

    #[test]
    fn unclosed_paragraphs_and_lists() {
        let c = norm("<p align=center>a<p>b<ul><li>x<li>y<ol><li>z</ol></ul>");
        assert_eq!(
            c.blocks,
            vec![
                Block::Paragraph {
                    spans: vec![Span {
                        text: "a".into(),
                        style: 0,
                        link: None
                    }],
                    align: Align::Center
                },
                Block::Paragraph {
                    spans: vec![Span {
                        text: "b".into(),
                        style: 0,
                        link: None
                    }],
                    align: Align::Start
                },
                Block::ListItem {
                    ordered: false,
                    depth: 0,
                    spans: vec![Span {
                        text: "x".into(),
                        style: 0,
                        link: None
                    }]
                },
                Block::ListItem {
                    ordered: false,
                    depth: 0,
                    spans: vec![Span {
                        text: "y".into(),
                        style: 0,
                        link: None
                    }]
                },
                Block::ListItem {
                    ordered: true,
                    depth: 1,
                    spans: vec![Span {
                        text: "z".into(),
                        style: 0,
                        link: None
                    }]
                },
            ]
        );
    }

    #[test]
    fn pre_keeps_whitespace() {
        let c = norm("<pre>\n  a  b\n c</pre><p>x</p>");
        assert_eq!(
            c.blocks[0],
            Block::Pre {
                text: "  a  b\n c".into()
            }
        );
    }

    #[test]
    fn deep_nesting_is_bounded() {
        let mut s = String::new();
        for _ in 0..10_000 {
            s.push_str("<div><b>");
        }
        s.push_str("deep");
        let c = norm(&s);
        assert_eq!(texts(&c), vec!["deep"]);
    }

    #[test]
    fn misnested_inline() {
        let c = norm("<b><p>x</b>y</p><p>z</p>");
        assert_eq!(texts(&c), vec!["xy", "z"]);
        let Block::Paragraph { spans, .. } = &c.blocks[1] else {
            panic!()
        };
        assert_eq!(spans[0].style, 0);
    }

    #[test]
    fn svg_image_and_skip() {
        let c = norm(
            "<svg><title>t</title><image xlink:href=\"a.png\"/><text>no</text></svg>\
             <script>var x = '<p>';</script><style>p{}</style><p>ok</p>",
        );
        assert_eq!(
            c.blocks[0],
            Block::Image {
                resource_id: "a.png".into(),
                alt: None
            }
        );
        assert_eq!(texts(&c)[1], "ok");
        assert_eq!(c.blocks.len(), 2);
    }
}
