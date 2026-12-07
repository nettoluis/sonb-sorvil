mod support;

use reader_core::mobi::huffcdic::HuffCdic;
use reader_core::mobi::{palmdoc, trailing};
use reader_core::{open, Block, Format, ReaderError};
use support::mobi::{
    huff_encode as encode, huff_tables, palmdoc_compress, resolve_filepos, Compression, MobiBuilder,
};
use support::{book_text, sections, spans, write_temp};

fn open_mobi(b: &MobiBuilder) -> Result<reader_core::Book, ReaderError> {
    open(&write_temp("book.mobi", &b.build()))
}

#[test]
fn palmdoc_roundtrip_and_known_vector() {
    // Hand-computed vector covering every code class:
    //   'a' 'b' 'c'          literals
    //   0xC4                 space + ('D' = 0xC4 ^ 0x80)
    //   0x80 0x2A            back-reference: dist 5, len 5  → "abc D"
    //   0x02 0xE9 0x21       2 verbatim bytes
    //   0x00                 literal NUL
    //   'x' 0x80 0x0F        overlapping back-reference: dist 1, len 10
    let compressed = [
        0x61, 0x62, 0x63, 0xC4, 0x80, 0x2A, 0x02, 0xE9, 0x21, 0x00, 0x78, 0x80, 0x0F,
    ];
    let mut expected = b"abc Dabc D\xE9!\x00".to_vec();
    expected.extend(std::iter::repeat_n(b'x', 11));
    assert_eq!(palmdoc::decompress(&compressed, 4096).unwrap(), expected);

    // Round trips through the test compressor.
    let samples: Vec<Vec<u8>> = vec![
        b"".to_vec(),
        b"Hello, hello, hello world! The quick brown fox jumps over the lazy dog.".to_vec(),
        "Dom Casmurro — São Paulo, coração, ação, 😀 emoji"
            .as_bytes()
            .to_vec(),
        (0u8..=255).collect(),
        b"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".to_vec(),
        "<p>Lorem ipsum dolor sit amet</p>".repeat(100).into_bytes(),
    ];
    for s in samples {
        let c = palmdoc_compress(&s);
        assert_eq!(palmdoc::decompress(&c, 1 << 20).unwrap(), s);
    }
    // Invalid back-reference is an error, not a panic.
    assert!(palmdoc::decompress(&[0x80, 0x2A], 4096).is_err());
    // Output limit enforced.
    assert_eq!(
        palmdoc::decompress(&compressed, 8),
        Err(ReaderError::TooLarge)
    );
}

// HUFF/CDIC: see `support::mobi::huff_tables` — tables hand-built from the
// format description. Lower-confidence coverage (our reading of the spec, not
// real kindlegen output).
#[test]
fn huffcdic_decodes_handbuilt_tables() {
    let (huff, cdics) = huff_tables();
    let mut dec = HuffCdic::new(&huff, &cdics).unwrap();
    assert_eq!(dec.phrase_count(), 4);
    assert_eq!(
        dec.decompress(&encode(&[0, 1, 2]), 4096).unwrap(),
        b"<p>Hello world</p>"
    );
    // Recursive phrase, used twice (memoized), mixed with literals.
    assert_eq!(
        dec.decompress(&encode(&[3, 3, 0, 1, 2]), 4096).unwrap(),
        b"<p>Hello world</p><p>Hello world</p><p>Hello world</p>"
    );
    // Corrupt tables are errors, not panics.
    assert!(HuffCdic::new(b"HUFF", &cdics).is_err());
    assert!(HuffCdic::new(
        &huff,
        &[b"CDIC\0\0\0\x10\0\0\0\x04\0\0\0\x02\xff\xff".to_vec()]
    )
    .is_err());

    // Full pipeline: a MOBI file with compression 17480.
    let records = vec![encode(&[3, 0, 1, 2]), encode(&[0, 1, 1, 2, 3])];
    let mut b = MobiBuilder::new("");
    b.huff = Some((huff, cdics, records));
    b.extra_flags = 0b10;
    let book = open_mobi(&b).unwrap();
    assert_eq!(
        book_text(&book),
        "Hello world\nHello world\nHello Hello world\nHello world"
    );
}

#[test]
fn mobi_strips_trailing_entries() {
    // Multi-byte UTF-8 text so characters straddle the 4096-byte record
    // boundaries (the multibyte-overlap entry matters), plus two TBS-like
    // entries with varying sizes (1- and 2-byte backward varints).
    let mut html = String::from("<html><body>");
    for i in 0..400 {
        html.push_str(&format!(
            "<p>Parágrafo {i}: ação, coração, “aspas” — 😀 ñ ü</p>"
        ));
    }
    html.push_str("</body></html>");
    for flags in [0b1u16, 0b11, 0b111, 0b1_0000_0011] {
        let mut b = MobiBuilder::new(&html);
        b.extra_flags = flags;
        let book = open_mobi(&b).unwrap();
        let text = book_text(&book);
        assert!(
            !text.contains('\u{FFFD}'),
            "flags {flags:#b}: replacement char"
        );
        let paras: Vec<String> = text.lines().map(str::to_string).collect();
        assert_eq!(paras.len(), 400, "flags {flags:#b}");
        for (i, p) in paras.iter().enumerate() {
            assert_eq!(
                p,
                &format!("Parágrafo {i}: ação, coração, “aspas” — 😀 ñ ü")
            );
        }
    }
    // Without stripping, the same records would be corrupt: prove the entries
    // are really there by stripping a record by hand.
    let rec = [b'h', b'i', 0x80, 0x01, 0x82];
    assert_eq!(trailing::strip_trailing_entries(&rec, 0b11).unwrap(), b"hi");
}

#[test]
fn mobi_metadata_from_exth() {
    let b = MobiBuilder::new("<p>Body text</p>")
        .exth_str(100, "Machado de Assis")
        .exth_str(100, "Second Author")
        .exth_str(101, "Garnier")
        .exth_str(103, "<p>A <b>classic</b> novel.</p>")
        .exth_str(104, "978-0-306-40615-7")
        .exth_str(105, "Fiction")
        .exth_str(503, "Dom Casmurro (updated)")
        .exth_str(524, "pt-BR");
    let book = open_mobi(&b).unwrap();
    let m = book.metadata();
    assert_eq!(book.format(), Format::Mobi6);
    assert_eq!(m.title, "Dom Casmurro (updated)");
    assert_eq!(m.authors, vec!["Machado de Assis", "Second Author"]);
    assert_eq!(m.publisher.as_deref(), Some("Garnier"));
    assert_eq!(m.description.as_deref(), Some("A classic novel."));
    assert_eq!(m.identifiers, vec!["978-0-306-40615-7"]);
    assert_eq!(m.subjects, vec!["Fiction"]);
    assert_eq!(m.language.as_deref(), Some("pt-BR"));

    // Without EXTH 503 the full name is used; without 524 the locale.
    let b = MobiBuilder::new("<p>x</p>");
    let book = open_mobi(&b).unwrap();
    assert_eq!(book.metadata().title, "Test Book");
    assert_eq!(book.metadata().language.as_deref(), Some("en"));
}

#[test]
fn mobi6_splits_sections_on_pagebreak() {
    let html = "<html><head><guide></guide></head><body>\
        <h1>One</h1><p>First chapter.</p><mbp:pagebreak/>\
        <h1>Two</h1><p>Second chapter.</p><MBP:PAGEBREAK></mbp:pagebreak>\
        <h1>Three</h1><p>Third chapter.</p><mbp:pagebreak />\
        </body></html>";
    let book = open_mobi(&MobiBuilder::new(html)).unwrap();
    assert_eq!(book.section_count(), 3);
    let s = sections(&book);
    assert_eq!(s[0].plain_text(), "One\nFirst chapter.");
    assert_eq!(s[1].plain_text(), "Two\nSecond chapter.");
    assert_eq!(s[2].plain_text(), "Three\nThird chapter.");
    assert!(matches!(s[1].blocks[0], Block::Heading { level: 1, .. }));
    // No guide TOC → headings fallback.
    let toc: Vec<(&str, u32)> = book
        .toc()
        .iter()
        .map(|e| (e.title.as_str(), e.section))
        .collect();
    assert_eq!(toc, vec![("One", 0), ("Two", 1), ("Three", 2)]);
}

#[test]
fn mobi6_filepos_toc_maps_to_section() {
    let template = "<html><head><guide><reference type=\"toc\" title=\"Contents\" filepos={{F:toc}} /></guide></head><body>\
        <p>Intro <a filepos={{F:c3}}>jump to three</a></p><mbp:pagebreak/>\
        {{T:c1}}<p>Chapter one text.</p><mbp:pagebreak/>\
        <p>Chapter two start.</p>{{T:c2}}<p id=\"x\">Chapter two middle.</p><mbp:pagebreak/>\
        {{T:c3}}<mbp:pagebreak/><p>Chapter three text.</p><mbp:pagebreak/>\
        {{T:toc}}<p>Contents</p>\
        <p><a filepos={{F:c1}}>Chapter One</a></p>\
        <blockquote><a filepos={{F:c2}}>Chapter Two, part 2</a></blockquote>\
        <p><a filepos={{F:c3}}>Chapter Three</a></p>\
        </body></html>";
    let html = resolve_filepos(template);
    let book = open_mobi(&MobiBuilder::new(&html)).unwrap();
    assert_eq!(book.section_count(), 5);
    let toc: Vec<(&str, u8, u32)> = book
        .toc()
        .iter()
        .map(|e| (e.title.as_str(), e.level, e.section))
        .collect();
    assert_eq!(
        toc,
        vec![
            ("Chapter One", 1, 1),
            ("Chapter Two, part 2", 2, 2),
            ("Chapter Three", 1, 3)
        ]
    );
    // Anchors resolve to the right block.
    let c2 = book.toc()[1].clone();
    let sec = book.section(c2.section).unwrap();
    let anchor = c2.anchor.unwrap();
    let (_, block) = sec.anchors.iter().find(|(id, _)| *id == anchor).unwrap();
    assert_eq!(
        sec.blocks[*block as usize].plain_text(),
        "Chapter two middle."
    );
    // c3 points just before a page break → it belongs to the next chapter.
    let c3 = &book.toc()[2];
    assert_eq!(
        book.section(c3.section).unwrap().plain_text(),
        "Chapter three text."
    );
    // Internal links are remapped to sorvil:// URLs.
    let first = book.section(0).unwrap();
    let link = spans(&first).into_iter().find_map(|s| s.link).unwrap();
    assert_eq!(
        link,
        format!("sorvil://section/3#{}", c3.anchor.clone().unwrap())
    );
}

#[test]
fn mobi_encrypted_returns_drm() {
    for enc in [1u16, 2] {
        let mut b = MobiBuilder::new("<p>secret</p>");
        b.encryption = enc;
        assert_eq!(open_mobi(&b).unwrap_err(), ReaderError::Drm);
    }
}

#[test]
fn mobi_cp1252_decoding() {
    // "Ação “quoted” – €5 café" in Windows-1252.
    let bytes: Vec<u8> = b"<p>A\xe7\xe3o \x93quoted\x94 \x96 \x805 caf\xe9</p>".to_vec();
    for compression in [Compression::None, Compression::PalmDoc] {
        let mut b = MobiBuilder::new("");
        b.html = bytes.clone();
        b.encoding = 1252;
        b.compression = compression;
        b.full_name = "Cr\u{e9}dito".into();
        let book = open_mobi(&b).unwrap();
        assert_eq!(book_text(&book), "Ação “quoted” – €5 café");
    }
}

#[test]
fn mobi_images_and_cover() {
    let png = support::epub::PNG_1X1.to_vec();
    let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xE0];
    jpeg.extend([1, 2, 3, 4]);
    let mut b = MobiBuilder::new("<p>before</p><img recindex=\"00002\" alt=\"pic\"><p>after</p>")
        .exth_u32(201, 0);
    b.images = vec![png.clone(), jpeg.clone()];
    let book = open_mobi(&b).unwrap();
    let s = book.section(0).unwrap();
    let Block::Image { resource_id, alt } = &s.blocks[1] else {
        panic!("{:?}", s.blocks)
    };
    assert_eq!(alt.as_deref(), Some("pic"));
    assert_eq!(book.resource(resource_id).unwrap(), jpeg);
    assert_eq!(book.cover().unwrap(), png);
    assert!(book.resource("rec:0").is_err());
    assert!(book.resource("rec:99999").is_err());
    assert!(book.resource("bogus").is_err());
}

#[test]
fn kf8_is_unsupported_and_combo_falls_back_to_mobi6() {
    let mut b = MobiBuilder::new("<p>kf8</p>");
    b.version = 8;
    assert_eq!(open_mobi(&b).unwrap_err(), ReaderError::UnsupportedFormat);

    let b = MobiBuilder::new("<p>combo text</p>").exth_u32(121, 5);
    let book = open_mobi(&b).unwrap();
    assert_eq!(book.format(), Format::Mobi6);
    assert_eq!(book_text(&book), "combo text");

    // A truncated KF8 (record table pointing past EOF) is still identified as KF8.
    let mut b = MobiBuilder::new("<p>kf8</p>");
    b.version = 8;
    b.images = vec![vec![0xFF, 0xD8, 0xFF, 0xE0, 1, 2, 3, 4]; 4];
    let bytes = b.build();
    let cut = write_temp("cut-kf8.mobi", &bytes[..bytes.len() - 30]);
    assert_eq!(open(&cut).unwrap_err(), ReaderError::UnsupportedFormat);
}

#[test]
fn truncated_image_area_still_opens() {
    let mut b = MobiBuilder::new("<p>text survives</p><img recindex=\"1\">");
    b.images = vec![vec![0xFF, 0xD8, 0xFF, 0xE0, 1, 2, 3, 4, 5, 6, 7, 8]; 3];
    let bytes = b.build();
    // Cut inside the trailing records (text intact): they fail lazily.
    let book = open(&write_temp("cut.mobi", &bytes[..bytes.len() - 30])).unwrap();
    let s = book.section(0).unwrap();
    assert_eq!(s.blocks[0].plain_text(), "text survives");
    let Block::Image { resource_id, .. } = &s.blocks[1] else {
        panic!("{:?}", s.blocks)
    };
    assert!(book.resource(resource_id).is_ok());
    assert!(book.resource("rec:4").is_err());
}
