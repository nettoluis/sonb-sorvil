//! Lightweight CSS: class/tag rules from linked stylesheets and `<style>` blocks.

mod support;

use reader_core::{open, style, Align, Block, Book, ReaderError, Span};
use support::epub::EpubBuilder;
use support::{sections, spans, write_temp};

fn open_epub(b: &EpubBuilder) -> Result<Book, ReaderError> {
    open(&write_temp("css.epub", &b.build()))
}

fn styled(spans: &[Span]) -> Vec<(String, u8)> {
    spans.iter().map(|s| (s.text.clone(), s.style)).collect()
}

fn block_spans(b: &Block) -> Vec<(String, u8)> {
    styled(b.spans().unwrap_or(&[]))
}

#[test]
fn css_class_bold_italic_center() {
    let css = "@charset \"utf-8\";\n\
               /* comment { font-weight: bold } */\n\
               @media print { .b { font-weight: normal } }\n\
               .b { font-weight: bold } .i, .other { font-style: italic }\n\
               p.center { text-align: center } .u { text-decoration: underline }\n\
               .sup { vertical-align: super } .sub { vertical-align: sub }\n\
               .mono { font-family: \"Courier New\", monospace }\n\
               .bi.big { font-weight: 800 } div p { font-style: italic } a:hover { font-weight: bold }";
    let body = "<p class=\"center\">Centered <span class=\"b\">bold</span> \
                <span class=\"i\">it</span> <span class=\"bi big\">both</span></p>\
                <p><span class=\"u\">u</span><span class=\"sup\">1</span><span class=\"sub\">2</span>\
                <span class=\"mono\">m</span> <span class=\"bi\">plain</span></p>\
                <div class=\"center\"><p>not centered</p></div>";
    let b = EpubBuilder::new("CSS")
        .doc("c1", "c1.xhtml", body)
        .resource("css", "s.css", "text/css", None, css.as_bytes());
    let book = open_epub(&b).unwrap();
    let s = book.section(0).unwrap();
    let Block::Paragraph { align, .. } = &s.blocks[0] else {
        panic!("{:?}", s.blocks)
    };
    assert_eq!(*align, Align::Center);
    assert_eq!(
        block_spans(&s.blocks[0]),
        vec![
            ("Centered ".to_string(), 0),
            ("bold".to_string(), style::BOLD),
            (" ".to_string(), 0),
            ("it".to_string(), style::ITALIC),
            (" ".to_string(), 0),
            ("both".to_string(), style::BOLD),
        ]
    );
    assert_eq!(
        block_spans(&s.blocks[1]),
        vec![
            ("u".to_string(), style::UNDERLINE),
            ("1".to_string(), style::SUP),
            ("2".to_string(), style::SUB),
            ("m".to_string(), style::MONO),
            (" plain".to_string(), 0),
        ]
    );
    // `p.center` does not match a div; descendant selectors are ignored.
    let Block::Paragraph { align, spans } = &s.blocks[2] else {
        panic!("{:?}", s.blocks)
    };
    assert_eq!(*align, Align::Start);
    assert_eq!(spans[0].style, 0);

    // `<style>` blocks apply too, and a missing stylesheet is harmless.
    let raw = "<?xml version=\"1.0\"?><html><head><link rel=\"stylesheet\" href=\"missing.css\"/>\
               <style type=\"text/css\">.em { font-style: italic }\n.c { text-align: center }</style>\
               </head><body><p class=\"c\"><span class=\"em\">styled</span></p></body></html>";
    let b = EpubBuilder::new("Style").raw_doc("c1", "c1.xhtml", raw);
    let book = open_epub(&b).unwrap();
    let s = book.section(0).unwrap();
    assert_eq!(
        s.blocks,
        vec![Block::Paragraph {
            spans: vec![Span {
                text: "styled".into(),
                style: style::ITALIC,
                link: None
            }],
            align: Align::Center
        }]
    );
}

#[test]
fn css_display_none_dropped() {
    let css = ".hidden { display: none } .pagenum { display: none } img.x { display: none }";
    let body = "<p>keep <span class=\"pagenum\">[12]</span>this</p>\
                <div class=\"hidden\"><p>gone</p><h2 id=\"h\">gone too</h2></div>\
                <p style=\"display:none\">inline gone</p>\
                <img class=\"x\" src=\"p.png\"/><hr class=\"hidden\"/><p>end</p>";
    let b = EpubBuilder::new("None")
        .doc("c1", "c1.xhtml", body)
        .resource("css", "s.css", "text/css", None, css.as_bytes())
        .resource("p", "p.png", "image/png", None, support::epub::PNG_1X1);
    let book = open_epub(&b).unwrap();
    let all = sections(&book);
    let texts: Vec<String> = all[0].blocks.iter().map(Block::plain_text).collect();
    assert_eq!(texts, vec!["keep this", "end"]);
}

#[test]
fn css_specificity_inline_over_class_over_tag() {
    let css = "p { font-weight: bold; font-style: italic; text-align: right }\n\
               .plain { font-weight: normal }\n\
               p.x { font-style: normal } .x { font-style: italic }\n\
               .l { text-align: left } .l { text-align: center }\n\
               b { font-weight: normal } span { text-decoration: underline }";
    let body = "<p>tag</p>\
                <p class=\"plain\">class</p>\
                <p class=\"plain\" style=\"font-weight: bold\">inline</p>\
                <p class=\"x\">tag.class</p>\
                <p class=\"l\">later wins</p>\
                <p class=\"l\" align=\"right\">css over align attr</p>\
                <p class=\"plain\"><b>b reset</b> <span style=\"text-decoration: none\">no u</span></p>";
    let b = EpubBuilder::new("Spec")
        .doc("c1", "c1.xhtml", body)
        .resource("css", "s.css", "text/css", None, css.as_bytes());
    let book = open_epub(&b).unwrap();
    let s = book.section(0).unwrap();
    let get = |i: usize| -> (Align, Vec<(String, u8)>) {
        match &s.blocks[i] {
            Block::Paragraph { align, spans } => (*align, styled(spans)),
            other => panic!("{other:?}"),
        }
    };
    let it = style::ITALIC;
    let bold = style::BOLD;
    assert_eq!(get(0), (Align::End, vec![("tag".into(), bold | it)]));
    assert_eq!(get(1), (Align::End, vec![("class".into(), it)]));
    assert_eq!(get(2), (Align::End, vec![("inline".into(), bold | it)]));
    assert_eq!(get(3), (Align::End, vec![("tag.class".into(), bold)]));
    assert_eq!(
        get(4),
        (Align::Center, vec![("later wins".into(), it | bold)])
    );
    assert_eq!(
        get(5),
        (
            Align::Center,
            vec![("css over align attr".into(), it | bold)]
        )
    );
    // `b { font-weight: normal }` (author rule) overrides the tag's own bold.
    assert_eq!(get(6), (Align::End, vec![("b reset no u".into(), it)]));
    let _ = spans(&s);
}
