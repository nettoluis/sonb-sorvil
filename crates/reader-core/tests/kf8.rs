//! KF8 (AZW3) and combo files: INDX/TAGX, FDST, skeleton reassembly, kindle:
//! URLs, NCX TOC, combo preference, robustness and the real-sample smoke test.

mod support;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use reader_core::limits::MAX_KF8_FRAGMENTS;
use reader_core::mobi::indx::{read_index, IndxHeader, Tagx};
use reader_core::mobi::skeleton::{reassemble, Fragment, Skeleton};
use reader_core::mobi::{fdst, indx};
use reader_core::{open, style, Align, Block, Book, Format, ReaderError, SECTION_CHAR_LIMIT};
use support::epub::PNG_1X1;
use support::kf8::{combo, fwd_varint, indx_records, Cncx, Kf8Builder, NcxItem, RawEntry};
use support::mobi::MobiBuilder;
use support::{book_text, sample_books_dir, sections, spans, write_temp, Rng};

const JPEG: &[u8] = &[
    0xFF, 0xD8, 0xFF, 0xE0, 0, 0x10, b'J', b'F', b'I', b'F', 0, 1,
];

fn doc(body: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><html xmlns=\"http://www.w3.org/1999/xhtml\">\
         <head><title>t</title><link rel=\"stylesheet\" type=\"text/css\" href=\"kindle:flow:0001?mime=text/css\"/></head>\
         <body aid=\"0\">{body}</body></html>"
    )
}

fn open_bytes(name: &str, bytes: &[u8]) -> Result<Book, ReaderError> {
    open(&write_temp(name, bytes))
}

fn words(n: usize) -> String {
    (0..n)
        .map(|i| format!("palavra{}", i % 97))
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn indx_tagx_parsing() {
    // Two control bytes; tag 2 has a two-bit mask (all bits set → byte length).
    let tags = [
        (1, 1, 0x01, 0),
        (2, 2, 0x06, 0),
        (0, 0, 0, 1),
        (3, 1, 0x03, 0),
        (0, 0, 0, 1),
    ];
    let mut cncx = Cncx::default();
    let hello = cncx.push("Hello");
    let ola = cncx.push("Olá");
    let mut body_a = vec![0x07, 0x02];
    body_a.extend(fwd_varint(3)); // byte length of tag 2 values
    body_a.extend(fwd_varint(hello)); // tag 1
    body_a.extend(fwd_varint(5)); // tag 2
    body_a.extend(fwd_varint(300));
    body_a.extend(fwd_varint(7)); // tag 3 ×2
    body_a.extend(fwd_varint(8));
    let mut body_b = vec![0x02, 0x00];
    body_b.extend(fwd_varint(9));
    body_b.extend(fwd_varint(10));
    let mut body_c = vec![0x01, 0x01];
    body_c.extend(fwd_varint(ola));
    body_c.extend(fwd_varint(1 << 20));
    let entries = [
        RawEntry {
            key: b"AA".to_vec(),
            body: body_a,
        },
        RawEntry {
            key: b"AB".to_vec(),
            body: body_b,
        },
        RawEntry {
            key: b"0000000420".to_vec(),
            body: body_c,
        },
    ];
    let records = indx_records(&tags, 2, &entries, 2, &[cncx.data]);
    assert_eq!(records.len(), 4); // header + 2 data records + CNCX

    let header = IndxHeader::parse(&records[0]).unwrap();
    assert_eq!((header.header_len, header.count, header.total), (192, 2, 3));
    assert_eq!(header.ncncx, 1);
    let tagx = Tagx::parse(&records[0][192..]).unwrap();
    assert_eq!(tagx.control_byte_count, 2);
    assert_eq!(tagx.entries.len(), 5);
    assert_eq!(tagx.entries[1].mask, 0x06);

    let get = |i: usize| {
        records
            .get(i)
            .cloned()
            .ok_or_else(|| ReaderError::NotFound(format!("record {i}")))
    };
    let index = read_index(&get, 0).unwrap();
    assert_eq!(index.entries.len(), 3);
    let a = &index.entries[0];
    assert_eq!(a.key, b"AA");
    assert_eq!(
        a.tags,
        vec![(1, vec![hello]), (2, vec![5, 300]), (3, vec![7, 8])]
    );
    assert_eq!(
        index.cncx_bytes(a.value(1, 0).unwrap()),
        Some(&b"Hello"[..])
    );
    assert_eq!(index.entries[1].tags, vec![(2, vec![9, 10])]);
    let c = &index.entries[2];
    assert_eq!(c.key_str(), "0000000420");
    assert_eq!(c.value(3, 0), Some(1 << 20));
    assert_eq!(
        index.cncx_bytes(c.value(1, 0).unwrap()),
        Some("Olá".as_bytes())
    );
    assert_eq!(index.cncx_bytes(0xFFFF_0000), None);

    // Corrupted / truncated records: errors or fewer values, never a panic.
    let mut rng = Rng(7);
    for round in 0..300 {
        let mut damaged = records.clone();
        let r = rng.below(damaged.len());
        if round % 2 == 0 {
            let cut = rng.below(damaged[r].len());
            damaged[r].truncate(cut);
        } else {
            let at = rng.below(damaged[r].len());
            damaged[r][at] = rng.next() as u8;
        }
        let get = |i: usize| {
            damaged
                .get(i)
                .cloned()
                .ok_or_else(|| ReaderError::NotFound(format!("record {i}")))
        };
        if let Ok(index) = read_index(&get, 0) {
            for e in &index.entries {
                for (_, v) in &e.tags {
                    if let Some(&o) = v.first() {
                        let _ = index.cncx_bytes(o);
                    }
                }
            }
        }
    }
    assert!(indx::forward_varint(&[0x7F, 0x7F], 0).is_none());
}

#[test]
fn skeleton_fragment_reassembly() {
    // Hand-built layout: skeleton A, its two fragments, skeleton B (no fragments).
    let skel_a = "<html><body aid=\"0\"><div aid=\"1\"></div></body></html>";
    let frag1 = "<p>one</p>";
    let frag2 = "<p>two</p>";
    let skel_b = "<html><body><p>three</p></body></html>";
    let text = format!("{skel_a}{frag1}{frag2}{skel_b}");
    let b_start = skel_a.len() + frag1.len() + frag2.len();
    let div_open = skel_a.find("<div aid=\"1\">").unwrap() + "<div aid=\"1\">".len();
    let skels = vec![
        Skeleton {
            name: "SKEL0".into(),
            frag_count: 2,
            start: 0,
            length: skel_a.len(),
        },
        Skeleton {
            name: "SKEL1".into(),
            frag_count: 0,
            start: b_start,
            length: skel_b.len(),
        },
    ];
    let frags = vec![
        Fragment {
            insert_pos: div_open,
            selector: Some("P-//*[@aid='1']".into()),
            file_number: 0,
            sequence: 0,
            start: 0,
            length: frag1.len(),
        },
        Fragment {
            // Second fragment goes right after the first one.
            insert_pos: div_open + frag1.len(),
            selector: Some("P-//*[@aid='1']".into()),
            file_number: 0,
            sequence: 1,
            start: frag1.len(),
            length: frag2.len(),
        },
    ];
    let files = reassemble(text.as_bytes(), &skels, &frags).unwrap();
    assert_eq!(files.len(), 2);
    assert_eq!(
        String::from_utf8(files[0].data.clone()).unwrap(),
        "<html><body aid=\"0\"><div aid=\"1\"><p>one</p><p>two</p></div></body></html>"
    );
    assert_eq!(files[0].start, 0);
    assert_eq!(files[1].start, b_start);
    assert_eq!(files[1].data, skel_b.as_bytes());
    // Fragments claiming more bytes than the text holds → error.
    let mut huge = frags.clone();
    huge[1].length = 1 << 30;
    assert!(reassemble(text.as_bytes(), &skels, &huge).is_err());

    // Through the whole pipeline: nested fragments, several INDX data records.
    let b = Kf8Builder::new()
        .file(&doc(
            "[[<h1>Title</h1>]][[<p>first <b>bold</b></p>]]<div>[[<p>second</p>]]</div>",
        ))
        .file(&doc("<p>no fragments</p>"))
        .file(&doc(
            "[[<p>a</p>]][[<p>b</p>]][[<p>c</p>]][[<p>d</p>]][[<p>e</p>]]",
        ));
    let book = open_bytes("reassembly.azw3", &b.build()).unwrap();
    assert_eq!(book.format(), Format::Kf8);
    assert_eq!(book.section_count(), 3);
    assert_eq!(
        book_text(&book),
        "Title\nfirst bold\nsecond\nno fragments\na\nb\nc\nd\ne"
    );
}

#[test]
fn fdst_splits_flows() {
    let mut rec = b"FDST".to_vec();
    rec.extend(12u32.to_be_bytes());
    rec.extend(3u32.to_be_bytes());
    for (s, e) in [(0u32, 5u32), (5, 9), (9, 12)] {
        rec.extend(s.to_be_bytes());
        rec.extend(e.to_be_bytes());
    }
    let text = b"<p/>.b{}<sv>";
    let ranges = fdst::parse(&rec, text.len()).unwrap();
    assert_eq!(ranges, vec![(0, 5), (5, 9), (9, 12)]);
    assert_eq!(
        fdst::split(text, Some(&ranges)),
        vec![b"<p/>.".to_vec(), b"b{}<".to_vec(), b"sv>".to_vec()]
    );
    assert_eq!(fdst::split(text, None), vec![text.to_vec()]);

    // Book level: CSS lives in flows 1 and 2, never leaks into the text.
    let mut b = Kf8Builder::new().file(&doc(
        "[[<p class=\"c\"><span class=\"b\">bold</span> and <span class=\"i\">italic</span></p>]]",
    ));
    b.flows = vec![
        ".b { font-weight: bold } .i { font-style: italic }".into(),
        ".c { text-align: center }".into(),
    ];
    b.files[0] = b.files[0].replace(
        "</head>",
        "<link type=\"text/css\" rel=\"stylesheet\" href=\"kindle:flow:0002?mime=text/css\"/></head>",
    );
    let book = open_bytes("flows.azw3", &b.build()).unwrap();
    let s = book.section(0).unwrap();
    let Block::Paragraph { align, spans } = &s.blocks[0] else {
        panic!("{:?}", s.blocks)
    };
    assert_eq!(*align, Align::Center);
    let got: Vec<(&str, u8)> = spans.iter().map(|s| (s.text.as_str(), s.style)).collect();
    assert_eq!(
        got,
        vec![
            ("bold", style::BOLD),
            (" and ", 0),
            ("italic", style::ITALIC)
        ]
    );
    assert_eq!(s.blocks.len(), 1);
}

#[test]
fn kindle_embed_resolves_image() {
    let mut b = Kf8Builder::new()
        .file(&doc(
            "[[<div><img src=\"kindle:flow:0002?mime=image/svg+xml\"/></div>]]",
        ))
        .file(&doc(
            "[[<p>pic</p><img src=\"kindle:embed:0002?mime=image/png\" alt=\"A pic\"/>\
             <svg><image xlink:href=\"kindle:embed:0001?mime=image/jpeg\"/></svg>\
             <img src=\"kindle:embed:0009\"/>]]",
        ))
        .exth_u32(201, 1);
    b.flows = vec![
        "p {}".into(),
        "<svg xmlns=\"http://www.w3.org/2000/svg\"><image xlink:href=\"kindle:embed:0001?mime=image/jpeg\"/></svg>".into(),
    ];
    b.images = vec![JPEG.to_vec(), PNG_1X1.to_vec()];
    let bytes = b.build();
    let book = open_bytes("embed.azw3", &bytes).unwrap();
    let all = sections(&book);
    let images: Vec<(String, Option<String>)> = all
        .iter()
        .flat_map(|s| s.blocks.iter())
        .filter_map(|b| match b {
            Block::Image { resource_id, alt } => Some((resource_id.clone(), alt.clone())),
            _ => None,
        })
        .collect();
    let first = images[0]
        .0
        .strip_prefix("rec:")
        .unwrap()
        .parse::<usize>()
        .unwrap();
    assert_eq!(
        images,
        vec![
            (format!("rec:{first}"), None),
            (format!("rec:{}", first + 1), Some("A pic".into())),
            (format!("rec:{first}"), None),
        ]
    );
    assert_eq!(book.resource(&images[0].0).unwrap(), JPEG);
    assert_eq!(book.resource(&images[1].0).unwrap(), PNG_1X1);
    assert_eq!(book.cover().unwrap(), PNG_1X1);
    assert!(book.resource("rec:0").is_err());
    assert!(book.resource(&format!("rec:{}", first + 2)).is_err()); // FDST record
}

#[test]
fn kindle_pos_link_resolves_to_section_anchor() {
    let long = words(9_000); // > 30k UTF-16 units: the chapter is split
    let b = Kf8Builder::new()
        .file(&doc(
            "[[<p>See <a href=\"{{L:ch2}}\">chapter two</a>, <a href=\"{{L:late}}\">the end</a> \
             and <a href=\"{{L:here}}\">here</a>.</p>]]{{T:here}}[[<p id=\"x\">local</p>]]",
        ))
        .file(&doc(&format!(
            "[[{{{{T:ch2}}}}<h2 id=\"c2\">Two</h2><p>{long}</p>]][[<p>{long}</p>{{{{T:late}}}}<p>Late</p>]]"
        )));
    let book = open_bytes("links.azw3", &b.build()).unwrap();
    assert!(book.section_count() >= 3, "{}", book.section_count());
    let s0 = book.section(0).unwrap();
    let links: Vec<(String, String)> = spans(&s0)
        .into_iter()
        .filter_map(|s| s.link.map(|l| (s.text, l)))
        .collect();
    assert_eq!(links.len(), 3, "{links:?}");
    for (text, link) in &links {
        let (section, anchor) = link
            .strip_prefix("sorvil://section/")
            .and_then(|r| r.split_once('#'))
            .unwrap_or_else(|| panic!("{text}: {link}"));
        let section: u32 = section.parse().unwrap();
        let target = book.section(section).unwrap();
        let block = target
            .anchors
            .iter()
            .find(|(id, _)| id == anchor)
            .map(|&(_, b)| b)
            .unwrap_or_else(|| panic!("{text}: anchor {anchor} not in section {section}"));
        let block_text = target.blocks[block as usize].plain_text();
        match text.as_str() {
            "chapter two" => {
                assert_eq!(section, 1);
                assert_eq!(block_text, "Two");
            }
            "the end" => {
                assert_eq!(section, book.section_count() - 1);
                assert_eq!(block_text, "Late");
            }
            "here" => {
                assert_eq!(section, 0);
                assert_eq!(block_text, "local");
            }
            other => panic!("unexpected link {other}"),
        }
    }
    for i in 0..book.section_count() {
        assert!(book.section(i).unwrap().char_count <= SECTION_CHAR_LIMIT);
    }
}

#[test]
fn kf8_ncx_toc() {
    let mut b = Kf8Builder::new()
        .file(&doc(
            "[[{{T:p1}}<h1>Part One</h1>]][[{{T:c1}}<h2>Chapter 1</h2><p>x</p>]]",
        ))
        .file(&doc("[[<p>intro</p>{{T:c2}}<h2>Chapter 2</h2><p>y</p>]]"))
        .file(&doc("[[{{T:p2}}<h1>Part Two</h1><p>z</p>]]"));
    // Breadth-first order with parent links, like real NCX indices.
    let item = |title: &str, level, parent, target: &str| NcxItem {
        title: title.into(),
        level,
        parent,
        target: target.into(),
    };
    b.ncx = vec![
        item("Part One", 0, None, "p1"),
        item("Part Two", 0, None, "p2"),
        item("Chapter 1", 1, Some(0), "c1"),
        item("Chapter 2 — ação", 1, Some(0), "c2"),
    ];
    let book = open_bytes("ncx.azw3", &b.build()).unwrap();
    let toc: Vec<(&str, u8, u32)> = book
        .toc()
        .iter()
        .map(|e| (e.title.as_str(), e.level, e.section))
        .collect();
    assert_eq!(
        toc,
        vec![
            ("Part One", 1, 0),
            ("Chapter 1", 2, 0),
            ("Chapter 2 — ação", 2, 1),
            ("Part Two", 1, 2),
        ]
    );
    for e in book.toc() {
        let s = book.section(e.section).unwrap();
        let anchor = e.anchor.as_deref().unwrap();
        let &(_, block) = s.anchors.iter().find(|(id, _)| id == anchor).unwrap();
        let text = s.blocks[block as usize].plain_text();
        assert!(e.title.starts_with(&text), "{} → {text}", e.title);
    }

    // Without an NCX the TOC falls back to h1/h2 headings.
    b.ncx.clear();
    let book = open_bytes("no-ncx.azw3", &b.build()).unwrap();
    let titles: Vec<&str> = book.toc().iter().map(|e| e.title.as_str()).collect();
    assert_eq!(
        titles,
        vec!["Part One", "Chapter 1", "Chapter 2", "Part Two"]
    );
}

fn combo_parts() -> (MobiBuilder, Kf8Builder) {
    let mut mobi6 = MobiBuilder::new("<p>mobi6 text</p><img recindex=\"1\">")
        .exth_str(100, "Autora")
        .exth_str(104, "9780306406157")
        .exth_str(503, "Combo");
    mobi6.images = vec![JPEG.to_vec(), PNG_1X1.to_vec()];
    let kf8 = Kf8Builder::new()
        .file(&doc(
            "[[<p>kf8 text</p><img src=\"kindle:embed:0002?mime=image/png\"/>]]",
        ))
        .exth_str(503, "Combo");
    (mobi6, kf8)
}

#[test]
fn combo_file_prefers_kf8_falls_back_to_mobi6() {
    let (mobi6, kf8) = combo_parts();
    let bytes = combo(&mobi6, &kf8);
    let book = open_bytes("combo.mobi", &bytes).unwrap();
    assert_eq!(book.format(), Format::Kf8);
    assert_eq!(book_text(&book).trim_end(), "kf8 text");
    let m = book.metadata();
    assert_eq!(m.title, "Combo");
    assert!(m.identifiers.contains(&"9780306406157".to_string()));
    // kindle:embed numbers count from the MOBI6 part's first image.
    let s = book.section(0).unwrap();
    let Block::Image { resource_id, .. } = &s.blocks[1] else {
        panic!("{:?}", s.blocks)
    };
    assert_eq!(book.resource(resource_id).unwrap(), PNG_1X1);

    // Broken KF8 part (SKEL index magic destroyed) → MOBI6 part.
    let needle = b"SKEL0000000000";
    let at = bytes
        .windows(needle.len())
        .position(|w| w == needle)
        .unwrap();
    let mut broken = bytes.clone();
    // The INDX data record holding the first SKEL entry: clobber its magic.
    let indx = broken[..at].windows(4).rposition(|w| w == b"INDX").unwrap();
    broken[indx..indx + 4].copy_from_slice(b"XXXX");
    let book = open_bytes("combo-broken.mobi", &broken).unwrap();
    assert_eq!(book.format(), Format::Mobi6);
    assert_eq!(book_text(&book).trim_end(), "mobi6 text");

    // KF8 part cut off (truncated download) → MOBI6 part still opens.
    let boundary = bytes.windows(8).position(|w| w == b"BOUNDARY").unwrap();
    let book = open_bytes("combo-cut.mobi", &bytes[..boundary + 200]).unwrap();
    assert_eq!(book.format(), Format::Mobi6);
    assert_eq!(book_text(&book).trim_end(), "mobi6 text");

    // A standalone KF8 with a broken index is an error, not a MOBI6 reading.
    let pure = kf8.build();
    let at = pure
        .windows(needle.len())
        .position(|w| w == needle)
        .unwrap();
    let mut broken = pure.clone();
    let indx = broken[..at].windows(4).rposition(|w| w == b"INDX").unwrap();
    broken[indx..indx + 4].copy_from_slice(b"XXXX");
    assert!(matches!(
        open_bytes("pure-broken.azw3", &broken),
        Err(ReaderError::Malformed(_))
    ));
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
    let _ = book.resource("rec:999999");
}

fn kf8_fixtures() -> Vec<(String, Vec<u8>)> {
    let long = words(7_000);
    let mut b = Kf8Builder::new()
        .file(&doc("[[<h1>{{T:a}}One</h1><p><a href=\"{{L:b}}\">to two</a></p>]]"))
        .file(&doc(&format!(
            "[[{{{{T:b}}}}<h2>Two</h2><p>{long}</p>]][[<p>{long}</p><img src=\"kindle:embed:0001\"/>]]"
        )))
        .exth_str(104, "9780306406157")
        .exth_u32(201, 0);
    b.images = vec![PNG_1X1.to_vec()];
    b.flows = vec![".x { font-weight: bold }".into()];
    b.ncx = vec![
        NcxItem {
            title: "One".into(),
            level: 0,
            parent: None,
            target: "a".into(),
        },
        NcxItem {
            title: "Two".into(),
            level: 0,
            parent: None,
            target: "b".into(),
        },
    ];
    let (mobi6, kf8) = combo_parts();
    let mut out = vec![
        ("fixture.azw3".to_string(), b.build()),
        ("combo.mobi".to_string(), combo(&mobi6, &kf8)),
    ];
    // Real samples, when available (small ones only, to keep the test fast).
    if let Some(dir) = sample_books_dir() {
        for rel in [
            "calibre/pg55752.calibre.azw3",
            "calibre/pg55752.calibre-both.mobi",
        ] {
            if let Ok(bytes) = std::fs::read(dir.join(rel)) {
                out.push((rel.replace('/', "_"), bytes));
            }
        }
    }
    out
}

#[test]
fn kf8_many_bad_fragments_is_bounded() {
    // One large skeleton without `aid` attributes, then thousands of fragments
    // (half of them empty) whose insert positions all lie past the end of the
    // file: each one falls back to the selector repair, which never matches.
    let filler: String = (0..20_000).map(|i| format!("w{} ", i % 97)).collect();
    let mut template = format!("<html><head><title>t</title></head><body><p>{filler}</p>");
    for i in 0..4_000 {
        if i % 2 == 0 {
            template.push_str("[[]]");
        } else {
            template.push_str(&format!("[[<i>{i}</i>]]"));
        }
    }
    template.push_str("</body></html>");
    let mut b = Kf8Builder::new().file(&template);
    b.compress = false;
    b.per_record = 1_000;
    b.frag_insert_override = Some(9_999_999_999);
    let bytes = b.build();

    let t = Instant::now();
    let result = open_bytes("many-bad-frags.azw3", &bytes);
    let elapsed = t.elapsed();
    assert!(
        elapsed < Duration::from_secs(1),
        "open took {elapsed:?} ({:?})",
        result.as_ref().map(|_| ())
    );
    if let Ok(book) = result {
        exercise(&book);
    }
}

#[test]
fn kf8_fragment_caps_and_work_budget() {
    let text = vec![b'x'; 1 << 20];
    let skel = |frag_count, length| Skeleton {
        name: "S".into(),
        frag_count,
        start: 0,
        length,
    };
    let frag = |insert_pos, length| Fragment {
        insert_pos,
        selector: None,
        file_number: 0,
        sequence: 0,
        start: 0,
        length,
    };

    // Empty fragments cost nothing in bytes but still count against the caps.
    let empty = vec![frag(0, 0); MAX_KF8_FRAGMENTS + 1];
    assert_eq!(
        reassemble(&text, &[skel(1, 10)], &empty),
        Err(ReaderError::TooLarge)
    );
    assert_eq!(
        reassemble(&text, &[skel(MAX_KF8_FRAGMENTS + 1, 10)], &[frag(0, 0)]),
        Err(ReaderError::TooLarge)
    );

    // Plausible insert positions in a long run of text without tags: every
    // fragment scans the whole tag-boundary window both ways. The work budget
    // stops it (Ok or TooLarge), instead of gigabytes of scanning.
    let n = 50_000;
    let frags: Vec<Fragment> = (0..n).map(|i| frag(300_000 + i, 1)).collect();
    let t = Instant::now();
    let result = reassemble(&text, &[skel(n, text.len() - n)], &frags);
    let elapsed = t.elapsed();
    assert!(elapsed < Duration::from_secs(1), "took {elapsed:?}");
    assert!(
        matches!(result, Ok(_) | Err(ReaderError::TooLarge)),
        "{result:?}"
    );
}

#[test]
fn kf8_truncated_never_panics() {
    let mut opened = 0;
    let mut failed = 0;
    for (name, bytes) in kf8_fixtures() {
        let book = open_bytes(&name, &bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(book.format(), Format::Kf8, "{name}");
        exercise(&book);
        for k in 0..20 {
            let len = bytes.len() * k / 20;
            match open_bytes(&name, &bytes[..len]) {
                Ok(book) => {
                    opened += 1;
                    exercise(&book);
                    // A cut standalone KF8 never opens as something else.
                    if name.ends_with(".azw3") {
                        assert_eq!(book.format(), Format::Kf8, "{name} cut at {len}");
                    }
                }
                Err(_) => failed += 1,
            }
        }
        let mut rng = Rng(0xA5A5_5A5A ^ bytes.len() as u64);
        for _ in 0..30 {
            let mut corrupt = bytes.clone();
            for _ in 0..1 + rng.below(8) {
                let at = rng.below(corrupt.len());
                corrupt[at] = rng.next() as u8;
            }
            match open_bytes(&name, &corrupt) {
                Ok(book) => {
                    opened += 1;
                    exercise(&book);
                }
                Err(_) => failed += 1,
            }
        }
    }
    // A standalone KF8 cut inside its text (like a partial download) is an error.
    let (_, pure) = &kf8_fixtures()[0];
    assert!(open_bytes("cut.azw3", &pure[..pure.len() / 4]).is_err());
    println!("damaged KF8 fixtures: {opened} opened, {failed} rejected");
    assert!(failed > 0);
}

// --- real samples --------------------------------------------------------------

fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            collect(&p, out);
        } else if p.is_file() {
            out.push(p);
        }
    }
}

fn check_text(book: &str, what: &str, text: &str) {
    assert!(!text.contains('\u{FFFD}'), "{book}: U+FFFD in {what}");
    if let Some(c) = text
        .chars()
        .find(|&c| c.is_control() && c != '\n' && c != '\t')
    {
        panic!("{book}: control char {c:?} in {what}");
    }
}

/// Opens every section and returns (sections, toc, chars, images, all-sections ms).
fn walk_book(name: &str, book: &Book) -> (u32, usize, u64, usize, f64) {
    let t = Instant::now();
    let mut chars = 0u64;
    let mut images = 0;
    for i in 0..book.section_count() {
        let s = book
            .section(i)
            .unwrap_or_else(|e| panic!("{name}: section {i}: {e}"));
        assert!(
            s.char_count <= SECTION_CHAR_LIMIT,
            "{name}: section {i} too big"
        );
        chars += u64::from(s.char_count);
        for b in &s.blocks {
            match b {
                Block::Image { resource_id, .. } => {
                    let data = book
                        .resource(resource_id)
                        .unwrap_or_else(|e| panic!("{name}: resource {resource_id}: {e}"));
                    assert!(!data.is_empty());
                    images += 1;
                }
                Block::Pre { text } => check_text(name, "pre", text),
                other => {
                    for sp in other.spans().unwrap_or(&[]) {
                        check_text(name, &format!("section {i}"), &sp.text);
                        if let Some(link) = &sp.link {
                            if let Some(rest) = link.strip_prefix("sorvil://section/") {
                                let sec: u32 = rest
                                    .split('#')
                                    .next()
                                    .and_then(|n| n.parse().ok())
                                    .unwrap_or(u32::MAX);
                                assert!(sec < book.section_count(), "{name}: bad link {link}");
                            }
                        }
                    }
                }
            }
        }
    }
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    (book.section_count(), book.toc().len(), chars, images, ms)
}

#[test]
#[ignore = "needs SORVIL_SAMPLE_BOOKS"]
fn real_kf8_smoke() {
    let dir = sample_books_dir().expect("set SORVIL_SAMPLE_BOOKS");
    let mut files = Vec::new();
    collect(&dir, &mut files);
    let mut totals: Vec<(String, Format, u64)> = Vec::new();
    let mut checked = 0;
    for path in &files {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let is_kf8 = name.ends_with(".azw3") || name.contains(".kf8.") || name.contains("-both.");
        if !is_kf8 {
            continue;
        }
        let t0 = Instant::now();
        let book = open(path).unwrap_or_else(|e| panic!("{name}: open failed: {e}"));
        let open_ms = t0.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(book.format(), Format::Kf8, "{name}");
        let m = book.metadata();
        check_text(&name, "title", &m.title);
        assert!(!m.title.trim().is_empty(), "{name}: empty title");
        if name.contains("calibre") {
            assert!(
                m.identifiers.iter().any(|i| i == "9780306406157"),
                "{name}: ISBN missing from {:?}",
                m.identifiers
            );
        }
        assert!(!book.toc().is_empty(), "{name}: empty TOC");
        for e in book.toc() {
            check_text(&name, "toc", &e.title);
            assert!(e.section < book.section_count(), "{name}: toc out of range");
            if let Some(a) = &e.anchor {
                let s = book.section(e.section).unwrap();
                assert!(
                    s.anchors.iter().any(|(id, _)| id == a),
                    "{name}: toc anchor {a} missing in section {}",
                    e.section
                );
            }
        }
        let (sections, toc, chars, images, all_ms) = walk_book(&name, &book);
        let counts = book.section_char_counts().unwrap();
        assert_eq!(counts.iter().map(|&c| u64::from(c)).sum::<u64>(), chars);
        assert!(chars > 10_000, "{name}: only {chars} chars");
        println!(
            "KF8  {name}: \"{}\" | {sections} sections, {toc} toc, {chars} chars, {images} images, cover={} | open {open_ms:.1} ms, all sections {all_ms:.1} ms",
            m.title,
            book.cover().map_or(0, |c| c.len()),
        );
        totals.push((name, Format::Kf8, chars));
        checked += 1;
    }
    assert!(
        checked > 0,
        "no KF8/AZW3/combo samples in {}",
        dir.display()
    );

    // Cross-format sanity: the same book in EPUB / MOBI6 / KF8 has a similar
    // amount of text (reassembly neither drops nor duplicates content).
    for stem in ["pg55752", "pg1342"] {
        let mut per_format: Vec<(String, u64)> = Vec::new();
        for path in &files {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if !name.starts_with(stem) {
                continue;
            }
            let Ok(book) = open(path) else { continue };
            let chars: u64 = book
                .section_char_counts()
                .unwrap()
                .iter()
                .map(|&c| u64::from(c))
                .sum();
            per_format.push((format!("{name} ({:?})", book.format()), chars));
        }
        let kf8: Vec<u64> = per_format
            .iter()
            .filter(|(n, _)| n.contains("(Kf8)"))
            .map(|&(_, c)| c)
            .collect();
        let others: Vec<u64> = per_format
            .iter()
            .filter(|(n, _)| !n.contains("(Kf8)"))
            .map(|&(_, c)| c)
            .collect();
        println!("{stem}: {per_format:?}");
        for &k in &kf8 {
            for &o in &others {
                let ratio = k as f64 / o as f64;
                assert!(
                    (0.9..=1.1).contains(&ratio),
                    "{stem}: KF8 {k} chars vs {o} (ratio {ratio:.3})"
                );
            }
        }
    }
}
