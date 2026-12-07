mod support;

use reader_core::{open, style, Align, Block, Format, ReaderError, Span};
use support::epub::{EpubBuilder, PNG_1X1};
use support::{book_text, sections, spans, write_temp};

fn open_epub(b: &EpubBuilder) -> Result<reader_core::Book, ReaderError> {
    open(&write_temp("book.epub", &b.build()))
}

fn span(text: &str, style: u8, link: Option<&str>) -> Span {
    Span {
        text: text.into(),
        style,
        link: link.map(str::to_string),
    }
}

#[test]
fn epub_opf_metadata_and_spine_order() {
    let mut b = EpubBuilder::new("Pride &amp; Prejudice")
        .doc("c1", "text/one.xhtml", "<p>One</p>")
        .doc("c2", "text/two.xhtml", "<p>Two</p>")
        .doc("c3", "text/three.xhtml", "<p>Three</p>");
    b.title = Some("Pride & Prejudice".into());
    b.creators = vec!["Jane Austen".into(), "C. E. Brock".into()];
    b.language = Some("en-GB".into());
    b.publisher = Some("Gutenberg".into());
    b.description = Some("A <i>novel</i>.".into());
    b.identifiers = vec![
        "http://www.gutenberg.org/1342".into(),
        "978-0-306-40615-7".into(),
    ];
    b.subjects = vec!["Fiction".into()];
    b.spine = Some(vec!["c3".into(), "c1".into(), "c2".into()]);
    b.docs[0].linear_no = true; // linear="no" is still included, in spine order
    let book = open_epub(&b).unwrap();
    let m = book.metadata();
    assert_eq!(book.format(), Format::Epub);
    assert_eq!(m.title, "Pride & Prejudice");
    assert_eq!(m.authors, vec!["Jane Austen", "C. E. Brock"]);
    assert_eq!(m.language.as_deref(), Some("en-GB"));
    assert_eq!(m.publisher.as_deref(), Some("Gutenberg"));
    assert_eq!(m.description.as_deref(), Some("A novel."));
    assert_eq!(
        m.identifiers,
        vec!["http://www.gutenberg.org/1342", "978-0-306-40615-7"]
    );
    assert_eq!(m.subjects, vec!["Fiction"]);
    assert_eq!(book.section_count(), 3);
    let texts: Vec<String> = sections(&book).iter().map(|s| s.plain_text()).collect();
    assert_eq!(texts, vec!["Three", "One", "Two"]);
    for (i, s) in sections(&book).iter().enumerate() {
        assert_eq!(s.index, i as u32);
    }
}

#[test]
fn epub3_nav_toc() {
    let mut b = EpubBuilder::new("Nav")
        .doc(
            "c1",
            "text/c1.xhtml",
            "<h1 id=\"top\">Chapter 1</h1><p>a</p><h2 id=\"s1\">Section 1.1</h2><p>b</p>",
        )
        .doc("c2", "text/c2.xhtml", "<h1>Chapter 2</h1><p>c</p>");
    b.nav = Some(
        "<ol><li><a href=\"text/c1.xhtml\">Chapter 1</a><ol>\
           <li><a href=\"text/c1.xhtml#s1\">Section 1.1</a></li></ol></li>\
         <li><span>Part II</span><ol><li><a href=\"text/c2.xhtml\">Chapter 2</a></li></ol></li></ol>"
            .into(),
    );
    // An NCX is present too, but the nav wins.
    b.ncx_nav_map = Some("<navPoint id=\"n\"><navLabel><text>NCX only</text></navLabel><content src=\"text/c2.xhtml\"/></navPoint>".into());
    let book = open_epub(&b).unwrap();
    let toc: Vec<(&str, u8, u32, Option<&str>)> = book
        .toc()
        .iter()
        .map(|e| (e.title.as_str(), e.level, e.section, e.anchor.as_deref()))
        .collect();
    assert_eq!(
        toc,
        vec![
            ("Chapter 1", 1, 0, None),
            ("Section 1.1", 2, 0, Some("s1")),
            ("Part II", 1, 1, None),
            ("Chapter 2", 2, 1, None),
        ]
    );
    let s0 = book.section(0).unwrap();
    assert!(s0.anchors.contains(&("s1".to_string(), 2)));
    assert!(s0.anchors.contains(&("top".to_string(), 0)));
}

#[test]
fn epub2_ncx_toc() {
    let mut b = EpubBuilder::new("Ncx")
        .doc("c1", "c1.xhtml", "<h1>One</h1><p id=\"p2\">x</p>")
        .doc("c2", "sub/c2.xhtml", "<h1>Two</h1>");
    b.ncx_nav_map = Some(
        "<navPoint id=\"a\" playOrder=\"1\"><navLabel><text>One</text></navLabel><content src=\"c1.xhtml\"/>\
           <navPoint id=\"b\" playOrder=\"2\"><navLabel><text> One,\n part 2 </text></navLabel><content src=\"c1.xhtml#p2\"/></navPoint>\
         </navPoint>\
         <navPoint id=\"c\" playOrder=\"3\"><navLabel><text>Two</text></navLabel><content src=\"sub/c2.xhtml\"/></navPoint>"
            .into(),
    );
    let book = open_epub(&b).unwrap();
    let toc: Vec<(&str, u8, u32, Option<&str>)> = book
        .toc()
        .iter()
        .map(|e| (e.title.as_str(), e.level, e.section, e.anchor.as_deref()))
        .collect();
    assert_eq!(
        toc,
        vec![
            ("One", 1, 0, None),
            ("One, part 2", 2, 0, Some("p2")),
            ("Two", 1, 1, None)
        ]
    );
}

#[test]
fn epub_cover_detection() {
    let jpg = b"\xFF\xD8\xFF\xE0fake-jpeg".to_vec();
    // EPUB3: properties="cover-image"
    let b = EpubBuilder::new("C3")
        .doc("c1", "c1.xhtml", "<p>x</p>")
        .resource("img", "images/other.png", "image/png", None, PNG_1X1)
        .resource(
            "cov",
            "images/c.jpg",
            "image/jpeg",
            Some("cover-image"),
            &jpg,
        );
    assert_eq!(open_epub(&b).unwrap().cover().unwrap(), jpg);
    // EPUB2: <meta name="cover" content="id">
    let mut b = EpubBuilder::new("C2")
        .doc("c1", "c1.xhtml", "<p>x</p>")
        .resource("front", "images/front.png", "image/png", None, PNG_1X1)
        .resource("other", "images/other.jpg", "image/jpeg", None, &jpg);
    b.cover_meta = Some("front".into());
    assert_eq!(open_epub(&b).unwrap().cover().unwrap(), PNG_1X1);
    // Neither → heuristic on "cover" in the name, else None.
    let b = EpubBuilder::new("C0")
        .doc("c1", "c1.xhtml", "<p>x</p>")
        .resource("i1", "images/cover.jpg", "image/jpeg", None, &jpg);
    assert_eq!(open_epub(&b).unwrap().cover().unwrap(), jpg);
    let b = EpubBuilder::new("None").doc("c1", "c1.xhtml", "<p>x</p>");
    assert_eq!(open_epub(&b).unwrap().cover(), None);
}

#[test]
fn epub_inline_styles_to_spans() {
    let body = r##"
        <h2 id="h">Title <em>here</em></h2>
        <p style="text-align: center">a <b>bold <i>both</i></b> <u>under</u> <code>mono</code>
           x<sup>2</sup> H<sub>2</sub>O <strong>s</strong><span style="font-style:italic">it</span></p>
        <p align="right">right<br/>next   line</p>
        <div style="text-align:justify"><p>justified</p>direct text</div>
        <p><a href="two.xhtml#t">internal</a> <a href="https://example.com/x?y=1">ext</a>
           <a href="#h">self</a> <a href="mailto:a@b.c">mail</a> <a href="javascript:alert(1)">js</a></p>
        <blockquote><p>quoted</p></blockquote>
        <ul><li>one</li><li>two<ol><li>nested</li></ol></li></ul>
        <pre>  line 1
    line 2</pre>
        <hr/>
        <p><img src="../images/fig%201.png" alt="Figure 1"/></p>
        <svg xmlns:xlink="http://www.w3.org/1999/xlink"><image xlink:href="../images/fig%201.png"/></svg>
        <p>   </p>
        <script>document.write("<p>no</p>")</script>
    "##;
    let b = EpubBuilder::new("Styles")
        .doc("c1", "text/one.xhtml", body)
        .doc("c2", "text/two.xhtml", "<p id=\"t\">target</p>")
        .resource("f1", "images/fig 1.png", "image/png", None, PNG_1X1);
    let book = open_epub(&b).unwrap();
    let s = book.section(0).unwrap();
    let blocks = &s.blocks;
    assert_eq!(
        blocks[0],
        Block::Heading {
            level: 2,
            spans: vec![span("Title ", 0, None), span("here", style::ITALIC, None)]
        }
    );
    assert_eq!(
        blocks[1],
        Block::Paragraph {
            align: Align::Center,
            spans: vec![
                span("a ", 0, None),
                span("bold ", style::BOLD, None),
                span("both", style::BOLD | style::ITALIC, None),
                span(" ", 0, None),
                span("under", style::UNDERLINE, None),
                span(" ", 0, None),
                span("mono", style::MONO, None),
                span(" x", 0, None),
                span("2", style::SUP, None),
                span(" H", 0, None),
                span("2", style::SUB, None),
                span("O ", 0, None),
                span("s", style::BOLD, None),
                span("it", style::ITALIC, None),
            ]
        }
    );
    assert_eq!(
        blocks[2],
        Block::Paragraph {
            align: Align::End,
            spans: vec![span("right\nnext line", 0, None)]
        }
    );
    assert_eq!(
        blocks[3],
        Block::Paragraph {
            align: Align::Justify,
            spans: vec![span("justified", 0, None)]
        }
    );
    assert_eq!(
        blocks[4],
        Block::Paragraph {
            align: Align::Justify,
            spans: vec![span("direct text", 0, None)]
        }
    );
    let Block::Paragraph { spans: links, .. } = &blocks[5] else {
        panic!("{:?}", blocks[5])
    };
    let got: Vec<(&str, Option<&str>)> = links
        .iter()
        .map(|s| (s.text.as_str(), s.link.as_deref()))
        .collect();
    assert_eq!(
        got,
        vec![
            ("internal", Some("sorvil://section/1#t")),
            (" ", None),
            ("ext", Some("https://example.com/x?y=1")),
            (" ", None),
            ("self", Some("sorvil://section/0#h")),
            (" ", None),
            ("mail", Some("mailto:a@b.c")),
            (" js", None),
        ]
    );
    assert_eq!(
        blocks[6],
        Block::Quote {
            spans: vec![span("quoted", 0, None)]
        }
    );
    assert_eq!(
        blocks[7],
        Block::ListItem {
            ordered: false,
            depth: 0,
            spans: vec![span("one", 0, None)]
        }
    );
    assert_eq!(
        blocks[8],
        Block::ListItem {
            ordered: false,
            depth: 0,
            spans: vec![span("two", 0, None)]
        }
    );
    assert_eq!(
        blocks[9],
        Block::ListItem {
            ordered: true,
            depth: 1,
            spans: vec![span("nested", 0, None)]
        }
    );
    assert_eq!(
        blocks[10],
        Block::Pre {
            text: "  line 1\n    line 2".into()
        }
    );
    assert_eq!(blocks[11], Block::Separator);
    assert_eq!(
        blocks[12],
        Block::Image {
            resource_id: "OEBPS/images/fig 1.png".into(),
            alt: Some("Figure 1".into())
        }
    );
    assert_eq!(
        blocks[13],
        Block::Image {
            resource_id: "OEBPS/images/fig 1.png".into(),
            alt: None
        }
    );
    assert_eq!(blocks.len(), 14);
    assert_eq!(book.resource("OEBPS/images/fig 1.png").unwrap(), PNG_1X1);
    assert!(matches!(
        book.resource("OEBPS/missing.png"),
        Err(ReaderError::NotFound(_))
    ));
    assert_eq!(s.anchors, vec![("h".to_string(), 0)]);
}

#[test]
fn epub_encryption_returns_drm() {
    let enc = |uri: &str, alg: &str| {
        format!(
            "<?xml version=\"1.0\"?><encryption xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\" \
             xmlns:enc=\"http://www.w3.org/2001/04/xmlenc#\"><enc:EncryptedData>\
             <enc:EncryptionMethod Algorithm=\"{alg}\"/><enc:CipherData>\
             <enc:CipherReference URI=\"{uri}\"/></enc:CipherData></enc:EncryptedData></encryption>"
        )
    };
    let base = || {
        EpubBuilder::new("Enc")
            .doc("c1", "c1.xhtml", "<p>text</p>")
            .resource(
                "f",
                "fonts/a.otf",
                "application/vnd.ms-opentype",
                None,
                b"OTTO",
            )
    };
    // Content encrypted (Adobe ADEPT style AES) → DRM.
    let mut b = base();
    b.encryption_xml = Some(enc(
        "OEBPS/c1.xhtml",
        "http://www.w3.org/2001/04/xmlenc#aes128-cbc",
    ));
    assert_eq!(open_epub(&b).unwrap_err(), ReaderError::Drm);
    // Obfuscation algorithm applied to a non-font → DRM.
    let mut b = base();
    b.encryption_xml = Some(enc("OEBPS/c1.xhtml", "http://www.idpf.org/2008/embedding"));
    assert_eq!(open_epub(&b).unwrap_err(), ReaderError::Drm);
    // Font obfuscation only → fine.
    let mut b = base();
    b.encryption_xml = Some(enc(
        "OEBPS/fonts/a.otf",
        "http://www.idpf.org/2008/embedding",
    ));
    let book = open_epub(&b).unwrap();
    assert_eq!(book_text(&book), "text");
}

#[test]
fn epub_without_container_is_unsupported() {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    zip.start_file("hello.txt", zip::write::SimpleFileOptions::default())
        .unwrap();
    std::io::Write::write_all(&mut zip, b"hi").unwrap();
    let bytes = zip.finish().unwrap().into_inner();
    assert_eq!(
        open(&write_temp("x.zip", &bytes)).unwrap_err(),
        ReaderError::UnsupportedFormat
    );
    assert_eq!(
        open(&write_temp("x.txt", b"plain text file")).unwrap_err(),
        ReaderError::UnsupportedFormat
    );
}

#[test]
fn epub_internal_links_survive_spans() {
    let b = EpubBuilder::new("L")
        .doc("c1", "a.xhtml", "<p>see <a href=\"b.xhtml\">b</a></p>")
        .doc("c2", "b.xhtml", "<p>b</p>");
    let book = open_epub(&b).unwrap();
    let links: Vec<String> = spans(&book.section(0).unwrap())
        .into_iter()
        .filter_map(|s| s.link)
        .collect();
    assert_eq!(links, vec!["sorvil://section/1"]);
}
