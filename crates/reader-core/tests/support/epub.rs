//! Minimal EPUB builder (zip writer). Documents live under `OEBPS/`.

use std::io::{Cursor, Write};

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

pub struct Doc {
    pub id: String,
    /// Path relative to `OEBPS/`.
    pub href: String,
    /// Body inner XHTML (wrapped in a full document unless `raw`).
    pub body: String,
    pub raw: bool,
    pub linear_no: bool,
}

pub struct Resource {
    pub id: String,
    pub href: String,
    pub media_type: String,
    pub properties: Option<String>,
    pub data: Vec<u8>,
}

pub struct EpubBuilder {
    pub title: Option<String>,
    pub creators: Vec<String>,
    pub language: Option<String>,
    pub publisher: Option<String>,
    pub description: Option<String>,
    pub identifiers: Vec<String>,
    pub subjects: Vec<String>,
    pub docs: Vec<Doc>,
    /// Spine order by id (defaults to `docs` order).
    pub spine: Option<Vec<String>>,
    pub resources: Vec<Resource>,
    /// Inner XHTML of `<nav epub:type="toc">`, written as `OEBPS/nav.xhtml`.
    pub nav: Option<String>,
    /// Inner XML of `<navMap>`, written as `OEBPS/toc.ncx`.
    pub ncx_nav_map: Option<String>,
    pub cover_meta: Option<String>,
    pub encryption_xml: Option<String>,
    pub extra_files: Vec<(String, Vec<u8>)>,
    pub deflate: bool,
}

pub fn xhtml(body: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE html>\n\
         <html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\">\
         <head><title>t</title><link rel=\"stylesheet\" href=\"s.css\"/>\
         <style>p {{ color: red; }}</style></head><body>{body}</body></html>"
    )
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

impl EpubBuilder {
    pub fn new(title: &str) -> Self {
        EpubBuilder {
            title: Some(title.to_string()),
            creators: vec!["Test Author".into()],
            language: Some("en".into()),
            publisher: None,
            description: None,
            identifiers: vec!["urn:uuid:12345678-1234-1234-1234-123456789abc".into()],
            subjects: Vec::new(),
            docs: Vec::new(),
            spine: None,
            resources: Vec::new(),
            nav: None,
            ncx_nav_map: None,
            cover_meta: None,
            encryption_xml: None,
            extra_files: Vec::new(),
            deflate: true,
        }
    }

    pub fn doc(mut self, id: &str, href: &str, body: &str) -> Self {
        self.docs.push(Doc {
            id: id.into(),
            href: href.into(),
            body: body.into(),
            raw: false,
            linear_no: false,
        });
        self
    }

    pub fn raw_doc(mut self, id: &str, href: &str, content: &str) -> Self {
        self.docs.push(Doc {
            id: id.into(),
            href: href.into(),
            body: content.into(),
            raw: true,
            linear_no: false,
        });
        self
    }

    pub fn resource(
        mut self,
        id: &str,
        href: &str,
        media_type: &str,
        properties: Option<&str>,
        data: &[u8],
    ) -> Self {
        self.resources.push(Resource {
            id: id.into(),
            href: href.into(),
            media_type: media_type.into(),
            properties: properties.map(str::to_string),
            data: data.to_vec(),
        });
        self
    }

    fn opf(&self) -> String {
        let mut meta = String::new();
        if let Some(t) = &self.title {
            meta += &format!("<dc:title>{}</dc:title>", esc(t));
        }
        for c in &self.creators {
            meta += &format!("<dc:creator>{}</dc:creator>", esc(c));
        }
        if let Some(l) = &self.language {
            meta += &format!("<dc:language>{l}</dc:language>");
        }
        if let Some(p) = &self.publisher {
            meta += &format!("<dc:publisher>{}</dc:publisher>", esc(p));
        }
        if let Some(d) = &self.description {
            meta += &format!("<dc:description>{}</dc:description>", esc(d));
        }
        for (i, id) in self.identifiers.iter().enumerate() {
            meta += &format!("<dc:identifier id=\"id{i}\">{}</dc:identifier>", esc(id));
        }
        for s in &self.subjects {
            meta += &format!("<dc:subject>{}</dc:subject>", esc(s));
        }
        if let Some(c) = &self.cover_meta {
            meta += &format!("<meta name=\"cover\" content=\"{c}\"/>");
        }
        let mut manifest = String::new();
        for d in &self.docs {
            manifest += &format!(
                "<item id=\"{}\" href=\"{}\" media-type=\"application/xhtml+xml\"/>",
                d.id, d.href
            );
        }
        for r in &self.resources {
            let props = r
                .properties
                .as_ref()
                .map(|p| format!(" properties=\"{p}\""))
                .unwrap_or_default();
            manifest += &format!(
                "<item id=\"{}\" href=\"{}\" media-type=\"{}\"{props}/>",
                r.id, r.href, r.media_type
            );
        }
        if self.nav.is_some() {
            manifest += "<item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/>";
        }
        let mut spine_attr = String::new();
        if self.ncx_nav_map.is_some() {
            manifest +=
                "<item id=\"ncx\" href=\"toc.ncx\" media-type=\"application/x-dtbncx+xml\"/>";
            spine_attr = " toc=\"ncx\"".into();
        }
        let order: Vec<String> = self
            .spine
            .clone()
            .unwrap_or_else(|| self.docs.iter().map(|d| d.id.clone()).collect());
        let mut spine = String::new();
        for id in order {
            let linear = self
                .docs
                .iter()
                .find(|d| d.id == id)
                .is_some_and(|d| d.linear_no);
            let attr = if linear { " linear=\"no\"" } else { "" };
            spine += &format!("<itemref idref=\"{id}\"{attr}/>");
        }
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
             <package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\" unique-identifier=\"id0\">\
             <metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\">{meta}</metadata>\
             <manifest>{manifest}</manifest><spine{spine_attr}>{spine}</spine></package>"
        )
    }

    pub fn build(&self) -> Vec<u8> {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        let method = if self.deflate {
            CompressionMethod::Deflated
        } else {
            CompressionMethod::Stored
        };
        let opts = SimpleFileOptions::default().compression_method(method);
        let mut put = |name: &str, data: &[u8], o: SimpleFileOptions| {
            zip.start_file(name, o).unwrap();
            zip.write_all(data).unwrap();
        };
        put("mimetype", b"application/epub+zip", stored);
        put(
            "META-INF/container.xml",
            b"<?xml version=\"1.0\"?><container version=\"1.0\" \
              xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\"><rootfiles>\
              <rootfile full-path=\"OEBPS/content.opf\" media-type=\"application/oebps-package+xml\"/>\
              </rootfiles></container>",
            opts,
        );
        if let Some(enc) = &self.encryption_xml {
            put("META-INF/encryption.xml", enc.as_bytes(), opts);
        }
        put("OEBPS/content.opf", self.opf().as_bytes(), opts);
        for d in &self.docs {
            let content = if d.raw {
                d.body.clone()
            } else {
                xhtml(&d.body)
            };
            put(&format!("OEBPS/{}", d.href), content.as_bytes(), opts);
        }
        for r in &self.resources {
            put(&format!("OEBPS/{}", r.href), &r.data, opts);
        }
        if let Some(nav) = &self.nav {
            let doc = xhtml(&format!(
                "<nav epub:type=\"toc\" id=\"toc\"><h1>Contents</h1>{nav}</nav>"
            ));
            put("OEBPS/nav.xhtml", doc.as_bytes(), opts);
        }
        if let Some(map) = &self.ncx_nav_map {
            let doc = format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
                 <ncx xmlns=\"http://www.daisy.org/z3986/2005/ncx/\" version=\"2005-1\">\
                 <head/><docTitle><text>T</text></docTitle><navMap>{map}</navMap></ncx>"
            );
            put("OEBPS/toc.ncx", doc.as_bytes(), opts);
        }
        for (name, data) in &self.extra_files {
            put(name, data, opts);
        }
        zip.finish().unwrap().into_inner()
    }
}

/// A tiny valid PNG (1×1, black).
pub const PNG_1X1: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x00, 0x00, 0x00, 0x00, 0x3A, 0x7E, 0x9B,
    0x55, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x60, 0x00, 0x00, 0x00,
    0x02, 0x00, 0x01, 0xE5, 0x27, 0xDE, 0xFC, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE,
    0x42, 0x60, 0x82,
];
