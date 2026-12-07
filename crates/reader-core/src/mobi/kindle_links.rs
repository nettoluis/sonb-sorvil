//! `kindle:` URLs used inside KF8 markup:
//! - `kindle:pos:fid:XXXX:off:YYYYYYYYYY` — internal link: fragment number and
//!   byte offset (both base 32);
//! - `kindle:embed:XXXX[?mime=…]` — resource number (base 32, 1-based) relative
//!   to the first resource record;
//! - `kindle:flow:XXXX[?mime=…]` — flow number (base 32) of the FDST table.

/// Parses a base-32 number written with the digits `0-9A-V` (case-insensitive).
pub fn base32(s: &str) -> Option<u64> {
    if s.is_empty() || s.len() > 12 {
        return None;
    }
    s.chars().try_fold(0u64, |acc, c| {
        let d = c.to_digit(32)?;
        Some(acc * 32 + u64::from(d))
    })
}

/// Strips a case-insensitive ASCII prefix.
fn strip_prefix_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let head = s.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| s.get(prefix.len()..))
        .flatten()
}

/// `kindle:pos:fid:XXXX:off:YYYY` → `(fid, off)`.
pub fn parse_pos(href: &str) -> Option<(u64, u64)> {
    let rest = strip_prefix_ci(href.trim(), "kindle:pos:fid:")?;
    let (fid, rest) = rest.split_once(':')?;
    let off = strip_prefix_ci(rest, "off:")?;
    let off_digits: &str = off
        .find(|c: char| !c.is_ascii_alphanumeric())
        .map_or(off, |i| off.get(..i).unwrap_or(off));
    Some((base32(fid)?, base32(off_digits)?))
}

/// The number part of `kindle:<kind>:XXXX[?…]`.
fn numbered(href: &str, prefix: &str) -> Option<u64> {
    let rest = strip_prefix_ci(href.trim(), prefix)?;
    let digits = rest
        .find(|c: char| !c.is_ascii_alphanumeric())
        .map_or(rest, |i| rest.get(..i).unwrap_or(rest));
    base32(digits)
}

/// `kindle:embed:XXXX[?mime=…]` → resource number (1-based).
pub fn parse_embed(href: &str) -> Option<u32> {
    numbered(href, "kindle:embed:").and_then(|n| u32::try_from(n).ok())
}

/// `kindle:flow:XXXX[?mime=…]` → flow number.
pub fn parse_flow(href: &str) -> Option<usize> {
    numbered(href, "kindle:flow:").and_then(|n| usize::try_from(n).ok())
}

/// Every `kindle:pos:fid:…:off:…` target found in raw markup bytes.
pub fn scan_pos_links(raw: &[u8]) -> Vec<(u64, u64)> {
    const NEEDLE: &[u8] = b"kindle:pos:fid:";
    let mut out = Vec::new();
    let mut from = 0usize;
    while let Some(i) = crate::util::find_ci(raw, NEEDLE, from) {
        let end = raw
            .get(i..)
            .unwrap_or_default()
            .iter()
            .position(|&b| matches!(b, b'"' | b'\'' | b'>' | b'<') || b.is_ascii_whitespace())
            .map_or(raw.len(), |p| i + p);
        if let Some(target) = std::str::from_utf8(raw.get(i..end).unwrap_or_default())
            .ok()
            .and_then(parse_pos)
        {
            out.push(target);
        }
        from = end.max(i + 1);
    }
    out
}

/// First `kindle:embed:XXXX` number found in raw markup (e.g. an SVG flow).
pub fn first_embed(raw: &[u8]) -> Option<u32> {
    const NEEDLE: &[u8] = b"kindle:embed:";
    let i = crate::util::find_ci(raw, NEEDLE, 0)?;
    let tail = raw.get(i..)?;
    let end = tail
        .iter()
        .take(64)
        .position(|&b| matches!(b, b'"' | b'\'' | b'>' | b'<' | b')') || b.is_ascii_whitespace())
        .unwrap_or(tail.len().min(64));
    parse_embed(std::str::from_utf8(tail.get(..end)?).ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_kindle_urls() {
        assert_eq!(base32("001T"), Some(61));
        assert_eq!(base32("00000004QN"), Some(4951));
        assert_eq!(base32("v"), Some(31));
        assert_eq!(base32("W"), None);
        assert_eq!(base32(""), None);
        assert_eq!(
            parse_pos("kindle:pos:fid:001T:off:00000004QN"),
            Some((61, 4951))
        );
        assert_eq!(
            parse_pos("KINDLE:POS:FID:0001:OFF:0000000000"),
            Some((1, 0))
        );
        assert_eq!(parse_pos("kindle:pos:fid:0001"), None);
        assert_eq!(parse_embed("kindle:embed:000A?mime=image/jpeg"), Some(10));
        assert_eq!(parse_embed("kindle:embed:"), None);
        assert_eq!(parse_flow("kindle:flow:0002?mime=text/css"), Some(2));
        assert_eq!(parse_flow("kindle:embed:0002"), None);
    }

    #[test]
    fn scans_links() {
        let raw = b"<a href=\"kindle:pos:fid:0002:off:000000000A\">x</a>\
                    <a href='kindle:pos:fid:zz:off:1'>bad</a><a href=\"kindle:pos:fid:1\"";
        assert_eq!(scan_pos_links(raw), vec![(2, 10)]);
        assert_eq!(
            first_embed(b"<image xlink:href=\"kindle:embed:0003?mime=image/png\"/>"),
            Some(3)
        );
    }
}
