//! `META-INF/container.xml` (rootfile) and `META-INF/encryption.xml` (DRM check).

use crate::error::malformed;
use crate::ReaderError;

pub(crate) fn xml_options<'a>() -> roxmltree::ParsingOptions<'a> {
    roxmltree::ParsingOptions {
        allow_dtd: true,
        nodes_limit: 4_000_000,
        ..roxmltree::ParsingOptions::default()
    }
}

/// Path of the OPF package document.
pub(crate) fn rootfile(container_xml: &str) -> Result<String, ReaderError> {
    let doc = roxmltree::Document::parse_with_options(container_xml, xml_options())
        .map_err(|e| malformed(format!("container.xml: {e}")))?;
    let rootfiles: Vec<roxmltree::Node> = doc
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "rootfile")
        .collect();
    let preferred = rootfiles
        .iter()
        .find(|n| n.attribute("media-type") == Some("application/oebps-package+xml"))
        .or_else(|| rootfiles.first());
    preferred
        .and_then(|n| n.attribute("full-path"))
        .map(|p| p.trim().trim_start_matches('/').to_string())
        .filter(|p| !p.is_empty())
        .ok_or_else(|| malformed("container.xml has no rootfile"))
}

const FONT_OBFUSCATION: &[&str] = &[
    "http://www.idpf.org/2008/embedding",
    "http://ns.adobe.com/pdf/enc#RC",
];

/// One `EncryptedData` entry: algorithm + target URI (relative to the zip root).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Encrypted {
    pub algorithm: String,
    pub uri: String,
}

pub(crate) fn parse_encryption(xml: &str) -> Result<Vec<Encrypted>, ReaderError> {
    let doc = roxmltree::Document::parse_with_options(xml, xml_options())
        .map_err(|e| malformed(format!("encryption.xml: {e}")))?;
    let mut out = Vec::new();
    for data in doc
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "EncryptedData")
    {
        let algorithm = data
            .descendants()
            .find(|n| n.is_element() && n.tag_name().name() == "EncryptionMethod")
            .and_then(|n| n.attribute("Algorithm"))
            .unwrap_or("")
            .trim()
            .to_string();
        let uri = data
            .descendants()
            .find(|n| n.is_element() && n.tag_name().name() == "CipherReference")
            .and_then(|n| n.attribute("URI"))
            .unwrap_or("")
            .trim()
            .to_string();
        out.push(Encrypted { algorithm, uri });
    }
    Ok(out)
}

/// `Err(Drm)` unless every encrypted resource is a font obfuscated with a known
/// font-obfuscation algorithm. `is_font(uri)` decides from the manifest / extension.
pub(crate) fn check_encryption(
    entries: &[Encrypted],
    is_font: impl Fn(&str) -> bool,
) -> Result<(), ReaderError> {
    for e in entries {
        let obfuscation = FONT_OBFUSCATION.contains(&e.algorithm.as_str());
        if !(obfuscation && is_font(&e.uri)) {
            return Err(ReaderError::Drm);
        }
    }
    Ok(())
}
