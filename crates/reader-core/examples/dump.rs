//! Debug helper: prints metadata, TOC and the text of selected sections.
//!
//! `cargo run -p reader-core --example dump -- <book> [section...]`

use std::path::Path;

use reader_core::Block;

fn main() {
    let mut args = std::env::args().skip(1);
    let Some(path) = args.next() else {
        eprintln!("usage: dump <book> [section...]");
        std::process::exit(2);
    };
    let book = match reader_core::open(Path::new(&path)) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(1);
        }
    };
    println!("format: {:?}", book.format());
    println!("metadata: {:#?}", book.metadata());
    println!("sections: {}", book.section_count());
    for e in book.toc() {
        println!(
            "toc: {}{} → {} {:?}",
            "  ".repeat(usize::from(e.level.saturating_sub(1))),
            e.title,
            e.section,
            e.anchor
        );
    }
    for arg in args {
        let Ok(i) = arg.parse::<u32>() else { continue };
        match book.section(i) {
            Ok(s) => {
                println!(
                    "=== section {i}: {} chars, anchors {:?}",
                    s.char_count, s.anchors
                );
                for b in &s.blocks {
                    match b {
                        Block::Paragraph { align, .. } => {
                            println!("[P {align:?}] {}", b.plain_text())
                        }
                        Block::Heading { level, .. } => println!("[H{level}] {}", b.plain_text()),
                        Block::Quote { .. } => println!("[Q] {}", b.plain_text()),
                        Block::ListItem { ordered, depth, .. } => {
                            println!("[LI {ordered} {depth}] {}", b.plain_text())
                        }
                        Block::Pre { text } => println!("[PRE] {text}"),
                        Block::Image { resource_id, alt } => {
                            println!("[IMG {resource_id}] {alt:?}")
                        }
                        Block::Separator => println!("[HR]"),
                    }
                    for span in b.spans().unwrap_or(&[]) {
                        if let Some(link) = &span.link {
                            println!("    link {:?} → {link}", span.text);
                        }
                    }
                }
            }
            Err(e) => println!("=== section {i}: error {e}"),
        }
    }
}
