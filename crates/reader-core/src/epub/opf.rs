//! OPF package document: metadata, manifest, spine.

use roxmltree::Node;

use crate::epub::container::xml_options;
use crate::epub::resolve_href;
use crate::error::malformed;
use crate::model::Metadata;
use crate::util::{collapse_ws, strip_tags};
use crate::ReaderError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ManifestItem {
    pub id: String,
    /// Zip path (resolved against the OPF location, percent-decoded).
    pub path: String,
    pub media_type: String,
    pub properties: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Package {
    pub metadata: Metadata,
    pub manifest: Vec<ManifestItem>,
    /// Manifest ids in reading order (all items, `linear="no"` included).
    pub spine: Vec<String>,
    /// `<spine toc="...">` (EPUB2 NCX id).
    pub ncx_id: Option<String>,
    /// `<meta name="cover" content="...">`.
    pub cover_meta: Option<String>,
}

impl Package {
    pub fn item(&self, id: &str) -> Option<&ManifestItem> {
        self.manifest.iter().find(|i| i.id == id)
    }
}

fn text_of(node: Node) -> String {
    let raw: String = node
        .descendants()
        .filter(|n| n.is_text())
        .filter_map(|n| n.text())
        .collect();
    collapse_ws(&raw)
}

pub(crate) fn parse(xml: &str, opf_path: &str) -> Result<Package, ReaderError> {
    let doc = roxmltree::Document::parse_with_options(xml, xml_options())
        .map_err(|e| malformed(format!("OPF: {e}")))?;
    let mut pkg = Package::default();
    let root = doc.root_element();
    let find = |name: &str| {
        root.descendants()
            .find(|n| n.is_element() && n.tag_name().name() == name)
    };

    if let Some(metadata) = find("metadata") {
        let m = &mut pkg.metadata;
        for node in metadata.descendants().filter(Node::is_element) {
            let value = || text_of(node);
            match node.tag_name().name() {
                "title" if m.title.is_empty() => m.title = value(),
                "creator" => {
                    let v = value();
                    if !v.is_empty() {
                        m.authors.push(v);
                    }
                }
                "language" if m.language.is_none() => {
                    m.language = Some(value()).filter(|v| !v.is_empty())
                }
                "publisher" if m.publisher.is_none() => {
                    m.publisher = Some(value()).filter(|v| !v.is_empty())
                }
                "description" if m.description.is_none() => {
                    m.description = Some(strip_tags(&value())).filter(|v| !v.is_empty())
                }
                "identifier" => {
                    let v = value();
                    if !v.is_empty() {
                        m.identifiers.push(v);
                    }
                }
                "subject" => {
                    let v = value();
                    if !v.is_empty() {
                        m.subjects.push(v);
                    }
                }
                "meta" => {
                    if node.attribute("name") == Some("cover") {
                        if let Some(c) = node.attribute("content") {
                            pkg.cover_meta = Some(c.trim().to_string());
                        }
                    }
                }
                _ => {}
            }
        }
    }

    if let Some(manifest) = find("manifest") {
        for item in manifest
            .children()
            .filter(|n| n.is_element() && n.tag_name().name() == "item")
        {
            let (Some(id), Some(href)) = (item.attribute("id"), item.attribute("href")) else {
                continue;
            };
            let Some((path, _)) = resolve_href(opf_path, href) else {
                continue;
            };
            pkg.manifest.push(ManifestItem {
                id: id.trim().to_string(),
                path,
                media_type: item
                    .attribute("media-type")
                    .unwrap_or("")
                    .trim()
                    .to_ascii_lowercase(),
                properties: item
                    .attribute("properties")
                    .unwrap_or("")
                    .split_whitespace()
                    .map(str::to_string)
                    .collect(),
            });
        }
    }

    if let Some(spine) = find("spine") {
        pkg.ncx_id = spine.attribute("toc").map(|s| s.trim().to_string());
        for itemref in spine
            .children()
            .filter(|n| n.is_element() && n.tag_name().name() == "itemref")
        {
            if let Some(idref) = itemref.attribute("idref") {
                pkg.spine.push(idref.trim().to_string());
            }
        }
    }
    Ok(pkg)
}
