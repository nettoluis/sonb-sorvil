//! Small helpers shared by the format modules. Everything here is panic-free on any input.

/// Saturating `usize` → `u32`.
pub(crate) fn to_u32(v: usize) -> u32 {
    u32::try_from(v).unwrap_or(u32::MAX)
}

/// Big-endian `u16` at `off`, if in bounds.
pub(crate) fn be_u16(data: &[u8], off: usize) -> Option<u16> {
    let b = data.get(off..off.checked_add(2)?)?;
    Some(u16::from_be_bytes([*b.first()?, *b.get(1)?]))
}

/// Big-endian `u32` at `off`, if in bounds.
pub(crate) fn be_u32(data: &[u8], off: usize) -> Option<u32> {
    let b = data.get(off..off.checked_add(4)?)?;
    Some(u32::from_be_bytes([
        *b.first()?,
        *b.get(1)?,
        *b.get(2)?,
        *b.get(3)?,
    ]))
}

/// Percent-decodes a URL component; invalid escapes are kept literally.
pub(crate) fn percent_decode(s: &str) -> String {
    if !s.contains('%') {
        return s.to_string();
    }
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while let Some(&b) = bytes.get(i) {
        if b == b'%' {
            let hi = bytes.get(i + 1).and_then(|c| (*c as char).to_digit(16));
            let lo = bytes.get(i + 2).and_then(|c| (*c as char).to_digit(16));
            if let (Some(hi), Some(lo)) = (hi, lo) {
                out.push(((hi << 4) | lo) as u8);
                i += 3;
                continue;
            }
        }
        out.push(b);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Returns the URL scheme (lowercased) if `href` starts with `scheme:`.
pub(crate) fn url_scheme(href: &str) -> Option<String> {
    let colon = href.find(':')?;
    let scheme = href.get(..colon)?;
    let mut chars = scheme.chars();
    let first = chars.next()?;
    if !first.is_ascii_alphabetic() {
        return None;
    }
    if chars.all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '-' || c == '.') {
        Some(scheme.to_ascii_lowercase())
    } else {
        None
    }
}

/// For hrefs with a scheme: `Some(Some(href))` if it is an allowed external link
/// (http/https/mailto), `Some(None)` for other schemes, `None` if it is relative.
pub(crate) fn external_link(href: &str) -> Option<Option<String>> {
    let scheme = url_scheme(href.trim())?;
    match scheme.as_str() {
        "http" | "https" | "mailto" => Some(Some(href.trim().to_string())),
        _ => Some(None),
    }
}

/// HTML whitespace (the characters collapsed in normal text).
pub(crate) fn is_html_ws(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{000C}')
}

/// Collapses HTML whitespace runs to one space and trims.
pub(crate) fn collapse_ws(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut pending = false;
    for c in s.chars() {
        if is_html_ws(c) {
            pending = !out.is_empty();
        } else if !c.is_control() {
            if pending {
                out.push(' ');
                pending = false;
            }
            out.push(c);
        }
    }
    out
}

/// Removes `<...>` tags from a metadata string (descriptions often embed HTML) and collapses whitespace.
pub(crate) fn strip_tags(s: &str) -> String {
    const BREAKING: &[&str] = &[
        "p",
        "br",
        "div",
        "li",
        "ul",
        "ol",
        "tr",
        "td",
        "th",
        "h1",
        "h2",
        "h3",
        "h4",
        "h5",
        "h6",
        "blockquote",
        "hr",
        "table",
    ];
    let mut out = String::with_capacity(s.len());
    let mut tag: Option<String> = None;
    for c in s.chars() {
        match (&mut tag, c) {
            (None, '<') => tag = Some(String::new()),
            (Some(name), '>') => {
                let name = name
                    .trim_start_matches('/')
                    .split(|c: char| c.is_whitespace() || c == '/')
                    .next()
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if BREAKING.contains(&name.as_str()) {
                    out.push(' ');
                }
                tag = None;
            }
            (Some(name), c) => {
                if name.len() < 16 {
                    name.push(c);
                }
            }
            (None, c) => out.push(c),
        }
    }
    collapse_ws(&out)
}

/// Case-insensitive (ASCII) search of `needle` in `hay` starting at `from`.
pub(crate) fn find_ci(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    let first = needle.first()?.to_ascii_lowercase();
    let last_start = hay.len().checked_sub(needle.len())?;
    let mut i = from;
    while i <= last_start {
        if hay.get(i).map(u8::to_ascii_lowercase) == Some(first)
            && hay
                .get(i..i + needle.len())
                .is_some_and(|w| w.eq_ignore_ascii_case(needle))
        {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// Decodes an (X)HTML / XML document: BOM sniffing, then the XML declaration's
/// `encoding`, then UTF-8 (lossy).
pub(crate) fn decode_markup(bytes: &[u8]) -> String {
    if let Some((enc, bom_len)) = encoding_rs::Encoding::for_bom(bytes) {
        let body = bytes.get(bom_len..).unwrap_or(&[]);
        let (text, _) = enc.decode_without_bom_handling(body);
        return text.into_owned();
    }
    let head = bytes.get(..bytes.len().min(1024)).unwrap_or(&[]);
    if head.starts_with(b"<?xml") {
        if let Some(label) = xml_declared_encoding(head) {
            if let Some(enc) = encoding_rs::Encoding::for_label(label.as_bytes()) {
                if enc != encoding_rs::UTF_8 {
                    let (text, _) = enc.decode_without_bom_handling(bytes);
                    return text.into_owned();
                }
            }
        }
    }
    String::from_utf8_lossy(bytes).into_owned()
}

fn xml_declared_encoding(head: &[u8]) -> Option<String> {
    let end = head.iter().position(|&b| b == b'>')?;
    let decl = std::str::from_utf8(head.get(..end)?).ok()?;
    let idx = decl.find("encoding")?;
    let rest = decl.get(idx + "encoding".len()..)?.trim_start();
    let rest = rest.strip_prefix('=')?.trim_start();
    let quote = rest.chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    let inner = rest.get(1..)?;
    let close = inner.find(quote)?;
    Some(inner.get(..close)?.trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_decoding() {
        assert_eq!(percent_decode("a%20b%zz%4"), "a b%zz%4");
        assert_eq!(percent_decode("caf%C3%A9"), "café");
    }

    #[test]
    fn schemes() {
        assert_eq!(url_scheme("https://x"), Some("https".into()));
        assert_eq!(url_scheme("../a:b"), None);
        assert_eq!(external_link("mailto:a@b"), Some(Some("mailto:a@b".into())));
        assert_eq!(external_link("javascript:x"), Some(None));
        assert_eq!(external_link("ch1.xhtml#x"), None);
    }

    #[test]
    fn tags_stripped_without_breaking_words() {
        assert_eq!(
            strip_tags("<p>A <i>word</i>.</p><p>B<br/>C</p>"),
            "A word. B C"
        );
    }

    #[test]
    fn find_case_insensitive() {
        assert_eq!(
            find_ci(b"abc<MBP:PageBreak/>", b"<mbp:pagebreak", 0),
            Some(3)
        );
        assert_eq!(find_ci(b"ab", b"abc", 0), None);
    }

    #[test]
    fn markup_decoding() {
        let latin = b"<?xml version=\"1.0\" encoding=\"iso-8859-1\"?><p>\xe9</p>";
        assert!(decode_markup(latin).contains('é'));
        let utf16 = [0xFFu8, 0xFE, b'<', 0, b'p', 0, b'>', 0];
        assert_eq!(decode_markup(&utf16), "<p>");
    }
}
