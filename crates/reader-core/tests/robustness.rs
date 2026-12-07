mod support;

use std::path::{Path, PathBuf};
use std::time::Instant;

use reader_core::{content_hash, open, Block, Book, Format, ReaderError, SECTION_CHAR_LIMIT};
use sha2::{Digest, Sha256};
use support::epub::{EpubBuilder, PNG_1X1};
use support::mobi::{huff_encode, huff_tables, resolve_filepos, Compression, MobiBuilder};
use support::{resolve_sample_dir, sample_books_dir, sections, workspace_root, write_temp, Rng};

fn words(seed: usize, units: usize) -> String {
    const W: &[&str] = &[
        "lorem",
        "ipsum",
        "dolor",
        "sit",
        "amet",
        "coração",
        "ação",
        "naïve",
        "über",
        "word",
    ];
    let mut s = String::new();
    let mut k = seed;
    while s.encode_utf16().count() < units {
        s.push_str(W[k % W.len()]);
        s.push(' ');
        k = k.wrapping_mul(31).wrapping_add(7);
    }
    s.trim_end().to_string()
}

#[test]
fn large_chapter_split_at_block_boundary_under_30k_utf16() {
    let paras: Vec<String> = (0..120)
        .map(|i| format!("P{i:03} {}", words(i, 1000)))
        .collect();
    let giant = format!("GIANT {}", words(999, 70_000));
    let mut body = String::from("<h1>Big chapter</h1>");
    for (i, p) in paras.iter().enumerate() {
        if i == 60 {
            body.push_str(&format!("<p>{giant}</p>"));
        }
        if i == 80 {
            body.push_str(&format!("<p id=\"mid\">{p}</p>"));
        } else {
            body.push_str(&format!("<p>{p}</p>"));
        }
    }
    let mut b = EpubBuilder::new("Big").doc("c1", "c1.xhtml", &body).doc(
        "c2",
        "c2.xhtml",
        "<p>See <a href=\"c1.xhtml#mid\">the middle</a>.</p>",
    );
    b.nav = Some(
        "<ol><li><a href=\"c1.xhtml\">Big</a></li><li><a href=\"c1.xhtml#mid\">Middle</a></li>\
         <li><a href=\"c2.xhtml\">Two</a></li></ol>"
            .into(),
    );
    let book = open(&write_temp("big.epub", &b.build())).unwrap();
    let all = sections(&book);
    let n = book.section_count() as usize;
    assert!(n >= 7, "expected the chapter to be split, got {n} sections");
    for s in &all {
        assert!(
            s.char_count <= SECTION_CHAR_LIMIT,
            "section {} has {}",
            s.index,
            s.char_count
        );
        let sum: u32 = s.blocks.iter().map(Block::char_count).sum();
        assert_eq!(sum, s.char_count);
    }
    // Chapter 2 comes right after the pieces of chapter 1.
    assert_eq!(all[n - 1].plain_text(), "See the middle.");
    // Every normal paragraph survives intact as one block, in order; the giant
    // one is split at whitespace into pieces that concatenate back.
    let blocks: Vec<String> = all[..n - 1]
        .iter()
        .flat_map(|s| s.blocks.iter().map(Block::plain_text))
        .collect();
    assert_eq!(blocks[0], "Big chapter");
    let giant_pieces: Vec<&String> = blocks
        .iter()
        .filter(|t| !t.starts_with('P') && *t != "Big chapter")
        .collect();
    assert!(giant_pieces.len() >= 3);
    let rejoined: String = giant_pieces.iter().map(|s| s.as_str()).collect();
    assert_eq!(rejoined, giant);
    let normal: Vec<&String> = blocks.iter().filter(|t| t.starts_with('P')).collect();
    assert_eq!(normal.len(), 120);
    for (i, t) in normal.iter().enumerate() {
        assert_eq!(**t, paras[i]);
    }
    // TOC and links are remapped to the section holding the anchor.
    let mid = book.toc().iter().find(|e| e.title == "Middle").unwrap();
    let sec = &all[mid.section as usize];
    let (_, bi) = sec.anchors.iter().find(|(id, _)| id == "mid").unwrap();
    assert!(sec.blocks[*bi as usize].plain_text().starts_with("P080 "));
    let two = book.toc().iter().find(|e| e.title == "Two").unwrap();
    assert_eq!(two.section as usize, n - 1);
    let link = all[n - 1]
        .blocks
        .iter()
        .filter_map(Block::spans)
        .flatten()
        .find_map(|s| s.link.clone())
        .unwrap();
    assert_eq!(link, format!("sorvil://section/{}#mid", mid.section));
    let counts = book.section_char_counts().unwrap();
    assert_eq!(counts, all.iter().map(|s| s.char_count).collect::<Vec<_>>());

    // MOBI6 without any page break: one huge chunk is split the same way.
    let mut html = String::from("<html><body>");
    for p in &paras {
        html.push_str(&format!("<p>{p}</p>"));
    }
    html.push_str("</body></html>");
    let book = open(&write_temp("big.mobi", &MobiBuilder::new(&html).build())).unwrap();
    assert!(book.section_count() >= 4);
    let total: usize = sections(&book)
        .iter()
        .inspect(|s| assert!(s.char_count <= SECTION_CHAR_LIMIT))
        .map(|s| s.blocks.len())
        .sum();
    assert_eq!(total, 120);
}

#[test]
fn char_counts_are_utf16() {
    let b = EpubBuilder::new("Emoji")
        .doc(
            "c1",
            "c1.xhtml",
            "<p>Olá 😀 mundo 𝄞!</p><p><b>漢字</b> é</p><hr/><img src=\"i.png\"/>",
        )
        .doc("c2", "c2.xhtml", "<p>👍🏽</p>")
        .resource("i", "i.png", "image/png", None, PNG_1X1);
    let book = open(&write_temp("emoji.epub", &b.build())).unwrap();
    let s0 = book.section(0).unwrap();
    let expected0 = "Olá 😀 mundo 𝄞!".encode_utf16().count() + "漢字 é".encode_utf16().count() + 2;
    assert_eq!("Olá 😀 mundo 𝄞!".encode_utf16().count(), 16);
    assert_eq!(s0.char_count as usize, expected0);
    let s1 = book.section(1).unwrap();
    assert_eq!(s1.char_count, 4); // two astral code points
    assert_eq!(book.section_char_counts().unwrap(), vec![s0.char_count, 4]);
}

#[test]
fn book_is_send_sync() {
    const fn assert_send_sync<T: Send + Sync>() {}
    const _: () = assert_send_sync::<Book>();
    // And usable across threads.
    let b = EpubBuilder::new("T").doc("c1", "c1.xhtml", "<p>threads</p>");
    let book = std::sync::Arc::new(open(&write_temp("t.epub", &b.build())).unwrap());
    let handles: Vec<_> = (0..4)
        .map(|_| {
            let book = std::sync::Arc::clone(&book);
            std::thread::spawn(move || book.section(0).unwrap().plain_text())
        })
        .collect();
    for h in handles {
        assert_eq!(h.join().unwrap(), "threads");
    }
}

fn exercise(book: &Book) {
    let _ = book.metadata();
    let _ = book.toc();
    let _ = book.cover();
    let _ = book.section_char_counts();
    for i in 0..book.section_count().min(64) {
        if let Ok(s) = book.section(i) {
            for b in &s.blocks {
                if let Block::Image { resource_id, .. } = b {
                    let _ = book.resource(resource_id);
                }
            }
        }
    }
    let _ = book.section(book.section_count());
    let _ = book.resource("../../etc/passwd");
}

fn fixtures() -> Vec<(&'static str, Vec<u8>)> {
    let mut full = EpubBuilder::new("Full")
        .doc("c1", "text/c1.xhtml", "<h1 id=\"a\">One</h1><p>x <a href=\"c2.xhtml#b\">link</a></p><img src=\"../img/p.png\"/>")
        .doc("c2", "text/c2.xhtml", &format!("<h1 id=\"b\">Two</h1><p>{}</p>", words(1, 40_000)))
        .resource("p", "img/p.png", "image/png", Some("cover-image"), PNG_1X1);
    full.nav = Some("<ol><li><a href=\"text/c1.xhtml\">One</a></li><li><a href=\"text/c2.xhtml#b\">Two</a></li></ol>".into());
    full.ncx_nav_map = Some("<navPoint id=\"n\"><navLabel><text>One</text></navLabel><content src=\"text/c1.xhtml\"/></navPoint>".into());
    let mut stored = EpubBuilder::new("Stored").doc("c1", "c1.xhtml", "<p>stored</p>");
    stored.deflate = false;

    let html = resolve_filepos(
        "<html><head><guide><reference type=\"toc\" filepos={{F:toc}}/></guide></head><body>\
         <p>Início <a filepos={{F:c2}}>→</a></p><img recindex=\"1\"><mbp:pagebreak/>\
         {{T:c2}}<p>Capítulo dois — ação</p><mbp:pagebreak/>{{T:toc}}<a filepos={{F:c2}}>Dois</a></body></html>",
    );
    let mut palm = MobiBuilder::new(&html)
        .exth_str(100, "Autor")
        .exth_str(104, "9780306406157")
        .exth_u32(201, 0);
    palm.extra_flags = 0b11;
    palm.images = vec![PNG_1X1.to_vec()];
    let mut cp = MobiBuilder::new("");
    cp.html = b"<p>caf\xe9 \x93x\x94</p>".to_vec();
    cp.encoding = 1252;
    cp.compression = Compression::None;
    let (huff, cdics) = huff_tables();
    let mut hc = MobiBuilder::new("");
    hc.huff = Some((
        huff,
        cdics,
        vec![huff_encode(&[3, 3]), huff_encode(&[0, 1, 2])],
    ));
    hc.extra_flags = 0b10;
    vec![
        ("full.epub", full.build()),
        ("stored.epub", stored.build()),
        ("palm.mobi", palm.build()),
        ("cp1252.mobi", cp.build()),
        ("huff.mobi", hc.build()),
    ]
}

#[test]
fn truncated_files_return_err_never_panic() {
    let mut opened = 0;
    let mut failed = 0;
    for (name, bytes) in fixtures() {
        // Sanity: the intact fixture opens.
        let book = open(&write_temp(name, &bytes)).unwrap_or_else(|e| panic!("{name}: {e}"));
        exercise(&book);
        // 20 truncation points.
        for k in 0..20 {
            let len = bytes.len() * k / 20;
            let path = write_temp(name, &bytes[..len]);
            match open(&path) {
                Ok(book) => {
                    opened += 1;
                    exercise(&book);
                }
                Err(_) => failed += 1,
            }
            let _ = std::fs::remove_file(path);
        }
        // Random byte corruption.
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15 ^ bytes.len() as u64);
        for _ in 0..40 {
            let mut corrupt = bytes.clone();
            for _ in 0..1 + rng.below(8) {
                let at = rng.below(corrupt.len());
                corrupt[at] = rng.next() as u8;
            }
            let path = write_temp(name, &corrupt);
            match open(&path) {
                Ok(book) => {
                    opened += 1;
                    exercise(&book);
                }
                Err(_) => failed += 1,
            }
            let _ = std::fs::remove_file(path);
        }
    }
    println!("damaged fixtures: {opened} opened, {failed} rejected");
    assert!(failed > 0);
}

// --- zip bomb ----------------------------------------------------------------

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

struct BitWriter {
    out: Vec<u8>,
    acc: u64,
    n: u32,
}

impl BitWriter {
    fn bits_lsb(&mut self, value: u32, count: u32) {
        self.acc |= u64::from(value) << self.n;
        self.n += count;
        while self.n >= 8 {
            self.out.push(self.acc as u8);
            self.acc >>= 8;
            self.n -= 8;
        }
    }
    /// Huffman codes are sent most-significant bit first.
    fn code(&mut self, code: u32, len: u32) {
        for k in (0..len).rev() {
            self.bits_lsb(code >> k & 1, 1);
        }
    }
    fn finish(mut self) -> Vec<u8> {
        if self.n > 0 {
            self.out.push(self.acc as u8);
        }
        self.out
    }
}

/// Raw deflate stream (fixed Huffman) inflating to `n` zero bytes.
fn deflate_zeros(n: usize) -> Vec<u8> {
    let mut w = BitWriter {
        out: Vec::new(),
        acc: 0,
        n: 0,
    };
    w.bits_lsb(1, 1); // BFINAL
    w.bits_lsb(1, 2); // BTYPE = 01 (fixed)
    w.code(0b0011_0000, 8); // literal 0
    let matches = (n - 1) / 258;
    for _ in 0..matches {
        w.code(0b1100_0101, 8); // length 258 (symbol 285)
        w.code(0, 5); // distance 1
    }
    for _ in 0..(n - 1) % 258 {
        w.code(0b0011_0000, 8);
    }
    w.code(0, 7); // end of block
    w.finish()
}

/// Minimal zip writer: (name, method, data, crc, declared uncompressed size).
fn raw_zip(entries: &[(&str, u16, Vec<u8>, u32, u32)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, method, data, crc, size) in entries {
        let offset = out.len() as u32;
        let header = |sig: u32, central: bool| {
            let mut h = Vec::new();
            h.extend(sig.to_le_bytes());
            if central {
                h.extend(20u16.to_le_bytes()); // version made by
            }
            h.extend(20u16.to_le_bytes()); // version needed
            h.extend(0u16.to_le_bytes()); // flags
            h.extend(method.to_le_bytes());
            h.extend(0u32.to_le_bytes()); // time/date
            h.extend(crc.to_le_bytes());
            h.extend((data.len() as u32).to_le_bytes());
            h.extend(size.to_le_bytes());
            h.extend((name.len() as u16).to_le_bytes());
            h.extend(0u16.to_le_bytes()); // extra
            if central {
                h.extend(0u16.to_le_bytes()); // comment
                h.extend(0u16.to_le_bytes()); // disk
                h.extend(0u16.to_le_bytes()); // internal attrs
                h.extend(0u32.to_le_bytes()); // external attrs
                h.extend(offset.to_le_bytes());
            }
            h.extend(name.as_bytes());
            h
        };
        out.extend(header(0x0403_4b50, false));
        out.extend(data);
        central.extend(header(0x0201_4b50, true));
    }
    let cd_offset = out.len() as u32;
    out.extend(&central);
    out.extend(0x0605_4b50u32.to_le_bytes());
    out.extend([0u8; 4]);
    out.extend((entries.len() as u16).to_le_bytes());
    out.extend((entries.len() as u16).to_le_bytes());
    out.extend((central.len() as u32).to_le_bytes());
    out.extend(cd_offset.to_le_bytes());
    out.extend(0u16.to_le_bytes());
    out
}

fn stored(name: &'static str, data: &[u8]) -> (&'static str, u16, Vec<u8>, u32, u32) {
    (name, 0, data.to_vec(), crc32(data), data.len() as u32)
}

fn epub_skeleton() -> Vec<(&'static str, u16, Vec<u8>, u32, u32)> {
    vec![
        stored("mimetype", b"application/epub+zip"),
        stored(
            "META-INF/container.xml",
            b"<container><rootfiles><rootfile full-path=\"content.opf\" \
              media-type=\"application/oebps-package+xml\"/></rootfiles></container>",
        ),
        stored(
            "content.opf",
            b"<package xmlns=\"http://www.idpf.org/2007/opf\"><metadata/><manifest>\
              <item id=\"c\" href=\"bomb.xhtml\" media-type=\"application/xhtml+xml\"/></manifest>\
              <spine><itemref idref=\"c\"/></spine></package>",
        ),
    ]
}

#[test]
fn zip_bomb_rejected() {
    let size = 65 * 1024 * 1024 + 1;
    let bomb = deflate_zeros(size);
    assert!(bomb.len() < 1024 * 1024);

    // 1. Honest declared size above the 64 MiB per-entry limit.
    let mut entries = epub_skeleton();
    entries.push(("bomb.xhtml", 8, bomb.clone(), 0, size as u32));
    let path = write_temp("bomb1.epub", &raw_zip(&entries));
    let start = Instant::now();
    match open(&path) {
        Err(e) => assert_eq!(e, ReaderError::TooLarge),
        Ok(book) => assert_eq!(book.section(0).unwrap_err(), ReaderError::TooLarge),
    }
    // 2. Lying declared size: the reader never inflates past what was declared.
    let mut entries = epub_skeleton();
    entries.push(("bomb.xhtml", 8, bomb.clone(), 0, 40_000));
    let path = write_temp("bomb2.epub", &raw_zip(&entries));
    match open(&path) {
        Err(e) => assert!(
            matches!(e, ReaderError::TooLarge | ReaderError::Malformed(_)),
            "{e:?}"
        ),
        Ok(book) => {
            let e = book.section(0).unwrap_err();
            assert!(
                matches!(e, ReaderError::TooLarge | ReaderError::Malformed(_)),
                "{e:?}"
            );
        }
    }
    // 3. Total declared size above 512 MiB.
    let mut entries = epub_skeleton();
    let names = ["a", "b", "c", "d", "e", "f", "g", "h", "i"];
    for name in names {
        entries.push((name, 8, bomb.clone(), 0, 60 * 1024 * 1024));
    }
    let path = write_temp("bomb3.epub", &raw_zip(&entries));
    assert_eq!(open(&path).unwrap_err(), ReaderError::TooLarge);
    assert!(
        start.elapsed().as_secs() < 20,
        "bomb handling took {:?}",
        start.elapsed()
    );
}

#[test]
fn content_hash_streaming_matches_sha256() {
    let abc = write_temp("abc.bin", b"abc");
    assert_eq!(
        content_hash(&abc).unwrap(),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    let empty = write_temp("empty.bin", b"");
    assert_eq!(
        content_hash(&empty).unwrap(),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    let mut rng = Rng(42);
    let data: Vec<u8> = (0..64 * 1024 * 3 + 123).map(|_| rng.next() as u8).collect();
    let path = write_temp("rand.bin", &data);
    let expected: String = Sha256::digest(&data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(content_hash(&path).unwrap(), expected);
    assert!(matches!(
        content_hash(Path::new("/nonexistent/sorvil/file")),
        Err(ReaderError::Io(_))
    ));
}

// --- real samples --------------------------------------------------------------

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            walk(&p, out);
        } else if p.is_file() {
            out.push(p);
        }
    }
}

/// "epub" | "mobi6" | "kf8" | other, by content.
fn sniff(path: &Path) -> &'static str {
    let Ok(data) = std::fs::read(path) else {
        return "other";
    };
    if data.starts_with(b"PK\x03\x04") {
        return "epub";
    }
    if data.get(60..68) != Some(b"BOOKMOBI".as_slice()) {
        return "other";
    }
    let rec0 = data
        .get(78..82)
        .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize)
        .unwrap_or(0);
    let version = data
        .get(rec0 + 0x24..rec0 + 0x28)
        .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
        .unwrap_or(0);
    if version >= 8 {
        "kf8"
    } else {
        "mobi6"
    }
}

fn check_text(book_name: &str, what: &str, text: &str) {
    assert!(
        !text.contains('\u{FFFD}'),
        "{book_name}: U+FFFD in {what}: {text:.200}"
    );
    if let Some(c) = text
        .chars()
        .find(|&c| c.is_control() && c != '\n' && c != '\t')
    {
        panic!("{book_name}: control char {:?} in {what}: {text:.200}", c);
    }
}

#[test]
fn sample_books_path_is_relative_to_workspace_root() {
    // The documented command runs from the repository root, while cargo runs
    // the tests from this crate's directory.
    let root = workspace_root();
    let manifest = std::fs::read_to_string(root.join("Cargo.toml")).unwrap();
    assert!(manifest.contains("[workspace]"), "{}", root.display());
    assert_eq!(resolve_sample_dir(".samples"), root.join(".samples"));
    assert_eq!(
        resolve_sample_dir("/srv/books/.samples"),
        Path::new("/srv/books/.samples")
    );
}

#[test]
#[ignore = "needs SORVIL_SAMPLE_BOOKS"]
fn real_books_smoke() {
    let dir = sample_books_dir().expect("set SORVIL_SAMPLE_BOOKS to a directory");
    let mut files = Vec::new();
    walk(&dir, &mut files);
    let mut checked = 0;
    for path in files {
        let kind = sniff(&path);
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if kind == "other" {
            continue;
        }
        let t0 = Instant::now();
        let result = open(&path);
        let open_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let book = result.unwrap_or_else(|e| panic!("{name}: open failed: {e}"));
        let m = book.metadata();
        assert!(!m.title.trim().is_empty(), "{name}: empty title");
        assert!(book.section_count() > 0, "{name}: no sections");
        if name.contains("calibre") {
            assert!(
                m.identifiers.iter().any(|i| i == "9780306406157"),
                "{name}: ISBN missing from {:?}",
                m.identifiers
            );
        }
        check_text(&name, "title", &m.title);
        for e in book.toc() {
            check_text(&name, "toc", &e.title);
            assert!(e.section < book.section_count(), "{name}: toc out of range");
        }
        let t1 = Instant::now();
        let mut total_chars: u64 = 0;
        let mut images = 0;
        let mut max_section_ms: f64 = 0.0;
        for i in 0..book.section_count() {
            let ts = Instant::now();
            let s = book
                .section(i)
                .unwrap_or_else(|e| panic!("{name}: section {i}: {e}"));
            max_section_ms = max_section_ms.max(ts.elapsed().as_secs_f64() * 1000.0);
            assert!(
                s.char_count <= SECTION_CHAR_LIMIT,
                "{name}: section {i} too big"
            );
            total_chars += u64::from(s.char_count);
            for b in &s.blocks {
                match b {
                    Block::Image { resource_id, .. } => {
                        let data = book
                            .resource(resource_id)
                            .unwrap_or_else(|e| panic!("{name}: resource {resource_id}: {e}"));
                        assert!(!data.is_empty());
                        images += 1;
                    }
                    Block::Pre { text } => check_text(&name, "pre", text),
                    other => {
                        for sp in other.spans().unwrap_or(&[]) {
                            check_text(&name, &format!("section {i}"), &sp.text);
                        }
                    }
                }
            }
        }
        let all_ms = t1.elapsed().as_secs_f64() * 1000.0;
        let counts = book.section_char_counts().unwrap();
        assert_eq!(
            counts.iter().map(|&c| u64::from(c)).sum::<u64>(),
            total_chars
        );
        assert!(total_chars > 10_000, "{name}: only {total_chars} chars");
        let format = match book.format() {
            Format::Epub => "EPUB",
            Format::Mobi6 => "MOBI6",
            Format::Kf8 => "KF8",
        };
        println!(
            "OK   {name}: {format} \"{}\" by {:?} | {} sections, {} toc, {} chars, {} images, cover={} | open {:.1} ms, all sections {:.1} ms (max {:.1} ms)",
            m.title,
            m.authors,
            book.section_count(),
            book.toc().len(),
            total_chars,
            images,
            book.cover().map_or(0, |c| c.len()),
            open_ms,
            all_ms,
            max_section_ms
        );
        checked += 1;
    }
    assert!(
        checked > 0,
        "no EPUB/MOBI/KF8 books found in {}",
        dir.display()
    );
}
