//! EPUB 2/3: container → OPF → spine chapters, nav/NCX TOC, cover, DRM check.

mod container;
mod opf;
mod toc;

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;
use std::sync::{Arc, Mutex};

use zip::result::ZipError;
use zip::ZipArchive;

use crate::book::{internal_link, Book, RawTocEntry, SectionLookup, Source};
use crate::css::{Stylesheet, MAX_CSS_BYTES};
use crate::error::malformed;
use crate::html::{normalize, Attrs, Chapter, Resolver};
use crate::limits::{MAX_ZIP_ENTRIES, MAX_ZIP_ENTRY, MAX_ZIP_TOTAL};
use crate::model::{Block, Format};
use crate::util::{decode_markup, external_link, percent_decode, url_scheme};
use crate::ReaderError;

/// Resolves `href` relative to the document `base_file` (a zip path) into a
/// normalized zip path and a percent-decoded fragment. Returns `None` for hrefs
/// with a scheme.
pub(crate) fn resolve_href(base_file: &str, href: &str) -> Option<(String, Option<String>)> {
    let href = href.trim();
    if url_scheme(href).is_some() {
        return None;
    }
    let (path_part, fragment) = match href.split_once('#') {
        Some((p, f)) => (p, Some(percent_decode(f)).filter(|f| !f.is_empty())),
        None => (href, None),
    };
    let path_part = path_part.split('?').next().unwrap_or("");
    let decoded = percent_decode(path_part).replace('\\', "/");
    if decoded.is_empty() {
        return Some((base_file.to_string(), fragment));
    }
    let mut segments: Vec<&str> = Vec::new();
    if !decoded.starts_with('/') {
        let dir = base_file.rsplit_once('/').map_or("", |(d, _)| d);
        segments.extend(dir.split('/').filter(|s| !s.is_empty()));
    }
    for seg in decoded.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            s => segments.push(s),
        }
    }
    Some((segments.join("/"), fragment))
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

fn zip_error(e: ZipError) -> ReaderError {
    match e {
        ZipError::Io(io) => ReaderError::Io(io.to_string()),
        ZipError::FileNotFound => ReaderError::NotFound("zip entry".into()),
        ZipError::UnsupportedArchive(msg) => {
            let lower = msg.to_ascii_lowercase();
            if lower.contains("password") || lower.contains("encrypt") {
                ReaderError::Drm
            } else {
                ReaderError::Malformed(format!("zip: {msg}"))
            }
        }
        other => ReaderError::Malformed(format!("zip: {other}")),
    }
}

/// The zip archive plus a name index. All reads enforce the size limits.
struct ZipStore {
    zip: Mutex<ZipArchive<BufReader<File>>>,
    /// name → (index, declared uncompressed size)
    entries: HashMap<String, (usize, u64)>,
    /// lowercase name → name
    lower: HashMap<String, String>,
}

impl ZipStore {
    fn open(path: &Path) -> Result<ZipStore, ReaderError> {
        let file = File::open(path)?;
        let zip = ZipArchive::new(BufReader::new(file)).map_err(zip_error)?;
        if zip.len() > MAX_ZIP_ENTRIES {
            return Err(ReaderError::TooLarge);
        }
        let mut entries = HashMap::with_capacity(zip.len());
        let mut lower = HashMap::with_capacity(zip.len());
        let mut total: u64 = 0;
        for i in 0..zip.len() {
            let entry = zip.by_index_data(i).map_err(zip_error)?;
            let size = entry.size();
            total = total.saturating_add(size);
            if entry.is_dir() {
                continue;
            }
            let Ok(name) = entry.name() else { continue };
            let name = name.into_owned();
            lower
                .entry(name.to_lowercase())
                .or_insert_with(|| name.clone());
            entries.entry(name).or_insert((i, size));
        }
        if total > MAX_ZIP_TOTAL {
            return Err(ReaderError::TooLarge);
        }
        // Avoid holding a reference into `zip` while moving it.
        let zip = Mutex::new(zip);
        Ok(ZipStore {
            zip,
            entries,
            lower,
        })
    }

    /// Actual entry name for a (possibly differently-cased) path.
    fn resolve(&self, path: &str) -> Option<&str> {
        if let Some((k, _)) = self.entries.get_key_value(path) {
            return Some(k.as_str());
        }
        self.lower.get(&path.to_lowercase()).map(String::as_str)
    }

    fn size(&self, path: &str) -> Option<u64> {
        self.entries.get(self.resolve(path)?).map(|&(_, s)| s)
    }

    fn read(&self, path: &str) -> Result<Vec<u8>, ReaderError> {
        let name = self
            .resolve(path)
            .ok_or_else(|| ReaderError::NotFound(path.to_string()))?;
        let &(index, declared) = self
            .entries
            .get(name)
            .ok_or_else(|| ReaderError::NotFound(path.to_string()))?;
        if declared > MAX_ZIP_ENTRY {
            return Err(ReaderError::TooLarge);
        }
        let mut zip = self.zip.lock().unwrap_or_else(|p| p.into_inner());
        let file = zip.by_index(index).map_err(zip_error)?;
        if file.encrypted() {
            return Err(ReaderError::Drm);
        }
        let capacity = usize::try_from(declared.min(16 * 1024 * 1024)).unwrap_or(0);
        let mut buf = Vec::with_capacity(capacity);
        file.take(declared + 1)
            .read_to_end(&mut buf)
            .map_err(|e| malformed(format!("{path}: {e}")))?;
        if buf.len() as u64 > declared {
            return Err(malformed(format!("{path}: larger than declared")));
        }
        Ok(buf)
    }

    fn read_string(&self, path: &str) -> Result<String, ReaderError> {
        Ok(decode_markup(&self.read(path)?))
    }
}

#[derive(Debug, Clone)]
struct SpineItem {
    path: String,
    media_type: String,
    size: u64,
}

struct EpubSource {
    store: ZipStore,
    spine: Vec<SpineItem>,
    chapter_of_path: HashMap<String, usize>,
    cover: Option<String>,
    /// Parsed stylesheets by zip path (`None` = unreadable / too big).
    css: Mutex<HashMap<String, Option<Arc<Stylesheet>>>>,
}

impl EpubSource {
    /// Parsed stylesheet at a zip path (cached for the whole book).
    fn stylesheet(&self, path: &str) -> Option<Arc<Stylesheet>> {
        let name = self.store.resolve(path)?.to_string();
        if let Some(cached) = lock(&self.css).get(&name) {
            return cached.clone();
        }
        let sheet = self
            .store
            .size(&name)
            .filter(|&size| size <= MAX_CSS_BYTES as u64)
            .and_then(|_| self.store.read_string(&name).ok())
            .map(|text| Arc::new(Stylesheet::parse(&text)));
        lock(&self.css).insert(name, sheet.clone());
        sheet
    }

    fn chapter_for(&self, path: &str) -> Option<usize> {
        if let Some(&c) = self.chapter_of_path.get(path) {
            return Some(c);
        }
        let actual = self.store.resolve(path)?;
        self.chapter_of_path.get(actual).copied()
    }
}

struct EpubResolver<'a> {
    src: &'a EpubSource,
    chapter: usize,
    base: &'a str,
    lookup: &'a dyn SectionLookup,
}

impl Resolver for EpubResolver<'_> {
    fn link(&self, attrs: &Attrs) -> Option<String> {
        let href = attrs.get("href").or_else(|| attrs.get("xlink:href"))?;
        if let Some(external) = external_link(href) {
            return external;
        }
        let (path, fragment) = resolve_href(self.base, href)?;
        let chapter = if path == self.base {
            self.chapter
        } else {
            self.src.chapter_for(&path)?
        };
        internal_link(self.lookup, chapter, fragment.as_deref())
    }

    fn image(&self, attrs: &Attrs) -> Option<String> {
        let src = attrs
            .get("src")
            .or_else(|| attrs.get("xlink:href"))
            .or_else(|| attrs.get("href"))?;
        let (path, _) = resolve_href(self.base, src)?;
        self.src.store.resolve(&path).map(str::to_string)
    }

    fn stylesheet(&self, href: &str) -> Option<Arc<Stylesheet>> {
        let (path, _) = resolve_href(self.base, href)?;
        self.src.stylesheet(&path)
    }
}

impl Source for EpubSource {
    fn chapter_count(&self) -> usize {
        self.spine.len()
    }

    fn chapter_size_bound(&self, chapter: usize) -> Option<u64> {
        self.spine.get(chapter).map(|s| s.size)
    }

    fn load_chapter(
        &self,
        chapter: usize,
        lookup: &dyn SectionLookup,
    ) -> Result<Chapter, ReaderError> {
        let item = self
            .spine
            .get(chapter)
            .ok_or_else(|| ReaderError::NotFound(format!("chapter {chapter}")))?;
        if item.media_type.starts_with("image/") {
            return Ok(Chapter {
                blocks: vec![Block::Image {
                    resource_id: item.path.clone(),
                    alt: None,
                }],
                anchors: Vec::new(),
            });
        }
        let text = self.store.read_string(&item.path)?;
        let resolver = EpubResolver {
            src: self,
            chapter,
            base: &item.path,
            lookup,
        };
        Ok(normalize(&text, &resolver))
    }

    fn resource(&self, id: &str) -> Result<Vec<u8>, ReaderError> {
        self.store.read(id)
    }

    fn cover(&self) -> Option<Vec<u8>> {
        self.store.read(self.cover.as_deref()?).ok()
    }
}

fn is_image(item: &opf::ManifestItem) -> bool {
    item.media_type.starts_with("image/")
        || [".jpg", ".jpeg", ".png", ".gif", ".webp", ".svg"]
            .iter()
            .any(|ext| item.path.to_ascii_lowercase().ends_with(ext))
}

fn find_cover(pkg: &opf::Package) -> Option<String> {
    if let Some(item) = pkg
        .manifest
        .iter()
        .find(|i| i.properties.iter().any(|p| p == "cover-image"))
    {
        return Some(item.path.clone());
    }
    if let Some(meta) = pkg.cover_meta.as_deref() {
        if let Some(item) = pkg.item(meta).filter(|i| is_image(i)) {
            return Some(item.path.clone());
        }
        if let Some(item) = pkg
            .manifest
            .iter()
            .find(|i| is_image(i) && i.path.ends_with(meta))
        {
            return Some(item.path.clone());
        }
    }
    pkg.manifest
        .iter()
        .find(|i| {
            is_image(i)
                && (i.id.to_ascii_lowercase().contains("cover")
                    || i.path.to_ascii_lowercase().contains("cover"))
        })
        .map(|i| i.path.clone())
}

fn is_font_path(pkg: &opf::Package, path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let by_ext = [
        ".ttf", ".otf", ".woff", ".woff2", ".ttc", ".eot", ".pfb", ".pfm", ".afm",
    ]
    .iter()
    .any(|e| lower.ends_with(e));
    let by_manifest = pkg.manifest.iter().any(|i| {
        i.path.eq_ignore_ascii_case(path)
            && (i.media_type.contains("font") || i.media_type == "application/vnd.ms-opentype")
    });
    by_ext || by_manifest
}

/// Opens an EPUB file.
pub(crate) fn open(path: &Path) -> Result<Book, ReaderError> {
    let store = ZipStore::open(path)?;
    let container = match store.read_string("META-INF/container.xml") {
        Ok(c) => c,
        Err(ReaderError::NotFound(_)) => return Err(ReaderError::UnsupportedFormat),
        Err(e) => return Err(e),
    };
    let opf_path = container::rootfile(&container)?;
    let pkg = opf::parse(&store.read_string(&opf_path)?, &opf_path)?;

    if store.resolve("META-INF/encryption.xml").is_some() {
        let xml = store.read_string("META-INF/encryption.xml")?;
        let entries = container::parse_encryption(&xml)?;
        container::check_encryption(&entries, |uri| {
            let target = resolve_href("", uri).map(|(p, _)| p).unwrap_or_default();
            is_font_path(&pkg, &target)
        })?;
    }

    let mut spine = Vec::new();
    let mut chapter_of_path = HashMap::new();
    for idref in &pkg.spine {
        let Some(item) = pkg.item(idref) else {
            continue;
        };
        let Some(actual) = store.resolve(&item.path).map(str::to_string) else {
            continue;
        };
        let size = store.size(&actual).unwrap_or(u64::MAX);
        chapter_of_path.entry(actual.clone()).or_insert(spine.len());
        spine.push(SpineItem {
            path: actual,
            media_type: item.media_type.clone(),
            size,
        });
    }
    if spine.is_empty() {
        return Err(malformed("EPUB spine is empty"));
    }

    let cover = find_cover(&pkg).and_then(|p| store.resolve(&p).map(str::to_string));
    let mut metadata = pkg.metadata.clone();
    if metadata.title.is_empty() {
        metadata.title = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
    }

    let source = EpubSource {
        store,
        spine,
        chapter_of_path,
        cover,
        css: Mutex::new(HashMap::new()),
    };
    let raw_toc = read_toc(&source, &pkg);
    Book::build(Format::Epub, metadata, Box::new(source), raw_toc)
}

fn read_toc(src: &EpubSource, pkg: &opf::Package) -> Vec<RawTocEntry> {
    let to_raw = |doc_path: &str, entries: Vec<toc::NavEntry>| -> Vec<RawTocEntry> {
        entries
            .into_iter()
            .filter_map(|e| {
                let (path, fragment) = resolve_href(doc_path, e.href.as_deref()?)?;
                let chapter = src.chapter_for(&path)?;
                Some(RawTocEntry {
                    title: e.title,
                    level: e.level,
                    chapter,
                    anchor: fragment,
                })
            })
            .collect()
    };
    if let Some(nav) = pkg
        .manifest
        .iter()
        .find(|i| i.properties.iter().any(|p| p == "nav"))
    {
        if let Ok(text) = src.store.read_string(&nav.path) {
            let entries = to_raw(&nav.path, toc::parse_nav(&text));
            if !entries.is_empty() {
                return entries;
            }
        }
    }
    let ncx = pkg
        .ncx_id
        .as_deref()
        .and_then(|id| pkg.item(id))
        .or_else(|| {
            pkg.manifest
                .iter()
                .find(|i| i.media_type == "application/x-dtbncx+xml")
        });
    if let Some(ncx) = ncx {
        if let Ok(text) = src.store.read_string(&ncx.path) {
            return to_raw(&ncx.path, toc::parse_ncx(&text));
        }
    }
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::resolve_href;

    #[test]
    fn href_resolution() {
        assert_eq!(
            resolve_href("OEBPS/text/ch1.xhtml", "../images/a%20b.png"),
            Some(("OEBPS/images/a b.png".into(), None))
        );
        assert_eq!(
            resolve_href("OEBPS/ch1.xhtml", "#note%201"),
            Some(("OEBPS/ch1.xhtml".into(), Some("note 1".into())))
        );
        assert_eq!(
            resolve_href("OEBPS/ch1.xhtml", "ch2.xhtml?x=1#a"),
            Some(("OEBPS/ch2.xhtml".into(), Some("a".into())))
        );
        assert_eq!(
            resolve_href("a.opf", "/OEBPS/x.xhtml").unwrap().0,
            "OEBPS/x.xhtml"
        );
        assert_eq!(resolve_href("OEBPS/a", "../../../x").unwrap().0, "x");
        assert_eq!(resolve_href("OEBPS/a", "http://x"), None);
    }
}
