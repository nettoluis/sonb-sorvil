//! Minimal KF8 writer: text flow (skeletons + fragments) and extra flows,
//! SKEL / FRAG / NCX INDX records with TAGX + CNCX, FDST, images, EXTH; plus a
//! combo (MOBI6 + BOUNDARY + KF8) assembler.
//!
//! Files are written as templates:
//! - `[[` … `]]` delimit a fragment (removed from the skeleton and stored after
//!   it, inserted back at its position);
//! - `{{T:name}}` marks a link target position (removed);
//! - `{{L:name}}` becomes `kindle:pos:fid:XXXX:off:YYYYYYYYYY` for that target.

use std::collections::HashMap;

use super::mobi::{exth_block, palmdoc_compress, pdb, trailing_entries, MobiBuilder};

/// Forward varint (7 bits per byte, MSB group first, high bit on the last byte).
pub fn fwd_varint(mut v: u64) -> Vec<u8> {
    let mut groups = vec![(v & 0x7F) as u8];
    v >>= 7;
    while v > 0 {
        groups.push((v & 0x7F) as u8);
        v >>= 7;
    }
    groups.reverse();
    *groups.last_mut().unwrap() |= 0x80;
    groups
}

pub fn base32(mut v: u64, width: usize) -> String {
    const DIGITS: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUV";
    let mut out = vec![b'0'; width];
    for slot in out.iter_mut().rev() {
        *slot = DIGITS[(v % 32) as usize];
        v /= 32;
    }
    String::from_utf8(out).unwrap()
}

/// One TAGX entry: (tag, values per entry, mask, end flag).
pub type Tag = (u8, u8, u8, u8);

/// An INDX entry: key + raw tag bytes (control bytes + values).
pub struct RawEntry {
    pub key: Vec<u8>,
    pub body: Vec<u8>,
}

/// INDX header record + one data record per chunk of `per_record` entries +
/// CNCX records (`cncx` already split into records).
pub fn indx_records(
    tags: &[Tag],
    control_bytes: u32,
    entries: &[RawEntry],
    per_record: usize,
    cncx: &[Vec<u8>],
) -> Vec<Vec<u8>> {
    let chunks: Vec<&[RawEntry]> = if entries.is_empty() {
        vec![]
    } else {
        entries.chunks(per_record.max(1)).collect()
    };
    let header = |len: u32, idxt: u32, count: u32, total: u32, ncncx: u32| {
        let mut h = b"INDX".to_vec();
        let words = [
            len,
            0,
            0,
            2,
            idxt,
            count,
            65001,
            u32::MAX,
            total,
            0,
            0,
            0,
            ncncx,
        ];
        for w in words {
            h.extend(w.to_be_bytes());
        }
        h.resize(len as usize, 0);
        h
    };
    let mut head = header(
        192,
        0,
        chunks.len() as u32,
        entries.len() as u32,
        cncx.len() as u32,
    );
    head.extend(b"TAGX");
    head.extend((12 + 4 * tags.len() as u32).to_be_bytes());
    head.extend(control_bytes.to_be_bytes());
    for t in tags {
        head.extend([t.0, t.1, t.2, t.3]);
    }
    let mut out = vec![head];
    for chunk in chunks {
        let mut body = Vec::new();
        let mut offsets = Vec::new();
        for e in chunk {
            offsets.push(192 + body.len());
            body.push(e.key.len() as u8);
            body.extend(&e.key);
            body.extend(&e.body);
        }
        let idxt = 192 + body.len();
        let mut rec = header(192, idxt as u32, chunk.len() as u32, 0, 0);
        rec.extend(body);
        rec.extend(b"IDXT");
        for o in offsets {
            rec.extend((o as u16).to_be_bytes());
        }
        out.push(rec);
    }
    out.extend(cncx.iter().cloned());
    out
}

/// CNCX builder: returns the offset of each pushed string.
#[derive(Default)]
pub struct Cncx {
    pub data: Vec<u8>,
}

impl Cncx {
    pub fn push(&mut self, s: &str) -> u64 {
        let off = self.data.len() as u64;
        self.data.extend(fwd_varint(s.len() as u64));
        self.data.extend(s.as_bytes());
        off
    }
}

fn values(vals: &[u64]) -> Vec<u8> {
    vals.iter().flat_map(|&v| fwd_varint(v)).collect()
}

/// A parsed template file.
struct ParsedFile {
    full: String,
    frags: Vec<(usize, usize)>,
    targets: Vec<(String, usize)>,
    links: Vec<(String, usize)>,
}

const LINK_LEN: usize = "kindle:pos:fid:0000:off:0000000000".len();

fn parse_template(t: &str) -> ParsedFile {
    let mut full = String::new();
    let mut frags = Vec::new();
    let mut targets = Vec::new();
    let mut links = Vec::new();
    let mut open = None;
    let mut rest = t;
    loop {
        let next = ["[[", "]]", "{{"]
            .iter()
            .filter_map(|m| rest.find(m).map(|i| (i, *m)))
            .min();
        let Some((i, m)) = next else {
            full.push_str(rest);
            break;
        };
        full.push_str(&rest[..i]);
        rest = &rest[i + 2..];
        match m {
            "[[" => open = Some(full.len()),
            "]]" => frags.push((open.take().expect("unbalanced ]]"), full.len())),
            _ => {
                let end = rest.find("}}").expect("unterminated {{");
                let tag = &rest[..end];
                rest = &rest[end + 2..];
                if let Some(name) = tag.strip_prefix("T:") {
                    targets.push((name.to_string(), full.len()));
                } else if let Some(name) = tag.strip_prefix("L:") {
                    links.push((name.to_string(), full.len()));
                    full.push_str(&"#".repeat(LINK_LEN));
                }
            }
        }
    }
    ParsedFile {
        full,
        frags,
        targets,
        links,
    }
}

/// An NCX entry: title, hlvl (0-based), parent index, target name.
pub struct NcxItem {
    pub title: String,
    pub level: u64,
    pub parent: Option<u64>,
    pub target: String,
}

/// Text flow 0, SKEL entries, FRAG entries, FRAG CNCX, target → (fid, off).
type Layout = (
    Vec<u8>,
    Vec<RawEntry>,
    Vec<RawEntry>,
    Cncx,
    HashMap<String, (u64, u64)>,
);

pub struct Kf8Builder {
    pub files: Vec<String>,
    /// Extra flows (flow 1, 2, …): CSS, SVG.
    pub flows: Vec<String>,
    pub images: Vec<Vec<u8>>,
    pub ncx: Vec<NcxItem>,
    pub exth: Vec<(u32, Vec<u8>)>,
    pub extra_flags: u16,
    pub compress: bool,
    pub full_name: String,
    /// Entries per INDX data record (to exercise multi-record indices).
    pub per_record: usize,
    /// When set, every FRAG entry claims this insert position (corrupt index).
    pub frag_insert_override: Option<u64>,
}

impl Kf8Builder {
    pub fn new() -> Self {
        Kf8Builder {
            files: Vec::new(),
            flows: Vec::new(),
            images: Vec::new(),
            ncx: Vec::new(),
            exth: Vec::new(),
            extra_flags: 0b11,
            compress: true,
            full_name: "KF8 Test".into(),
            per_record: 2,
            frag_insert_override: None,
        }
    }

    pub fn file(mut self, template: &str) -> Self {
        self.files.push(template.to_string());
        self
    }

    pub fn exth_str(mut self, kind: u32, value: &str) -> Self {
        self.exth.push((kind, value.as_bytes().to_vec()));
        self
    }

    pub fn exth_u32(mut self, kind: u32, value: u32) -> Self {
        self.exth.push((kind, value.to_be_bytes().to_vec()));
        self
    }

    /// Virtual position of every target and the resulting text pieces.
    fn layout(&self) -> Layout {
        let mut parsed: Vec<ParsedFile> = self.files.iter().map(|t| parse_template(t)).collect();
        // Virtual positions: concatenation of the full documents.
        let mut starts = Vec::new();
        let mut acc = 0usize;
        for p in &parsed {
            starts.push(acc);
            acc += p.full.len();
        }
        // Fragment insert positions (global order).
        let mut inserts: Vec<usize> = Vec::new();
        for (p, &s) in parsed.iter().zip(&starts) {
            for &(fs, _) in &p.frags {
                inserts.push(s + fs);
            }
        }
        let mut targets: HashMap<String, (u64, u64)> = HashMap::new();
        for (p, &s) in parsed.iter().zip(&starts) {
            for (name, off) in &p.targets {
                let pos = s + off;
                let fid = inserts
                    .iter()
                    .rposition(|&i| i <= pos)
                    .expect("no fragment before target");
                targets.insert(name.clone(), (fid as u64, (pos - inserts[fid]) as u64));
            }
        }
        for p in &mut parsed {
            for (name, off) in p.links.clone() {
                let (fid, o) = targets.get(&name).copied().unwrap_or((0, 0));
                let link = format!("kindle:pos:fid:{}:off:{}", base32(fid, 4), base32(o, 10));
                p.full.replace_range(off..off + LINK_LEN, &link);
            }
        }
        // Text flow: skeleton then fragments, per file.
        let mut text = Vec::new();
        let mut skel = Vec::new();
        let mut frag = Vec::new();
        let mut cncx = Cncx::default();
        let mut selectors: HashMap<usize, u64> = HashMap::new();
        let mut fid = 0usize;
        for (fi, (p, &s)) in parsed.iter().zip(&starts).enumerate() {
            let bytes = p.full.as_bytes();
            let mut skeleton = Vec::new();
            let mut last = 0;
            for &(a, b) in &p.frags {
                skeleton.extend(&bytes[last..a]);
                last = b;
            }
            skeleton.extend(&bytes[last..]);
            let skel_start = text.len();
            assert_eq!(skel_start, s, "layout mismatch");
            text.extend(&skeleton);
            let mut body = vec![0x05u8]; // tag 1 count 1, tag 6 count 1
            body.extend(values(&[
                p.frags.len() as u64,
                skel_start as u64,
                skeleton.len() as u64,
            ]));
            skel.push(RawEntry {
                key: format!("SKEL{fi:010}").into_bytes(),
                body,
            });
            let mut within = 0u64;
            for (seq, &(a, b)) in p.frags.iter().enumerate() {
                text.extend(&bytes[a..b]);
                let sel = *selectors
                    .entry(fi)
                    .or_insert_with(|| cncx.push(&format!("P-//*[@aid='{fi}']")));
                let mut body = vec![0x0Fu8];
                body.extend(values(&[
                    sel,
                    fi as u64,
                    (fid + seq) as u64,
                    within,
                    (b - a) as u64,
                ]));
                within += (b - a) as u64;
                let insert = self.frag_insert_override.unwrap_or((s + a) as u64);
                frag.push(RawEntry {
                    key: format!("{insert:010}").into_bytes(),
                    body,
                });
            }
            fid += p.frags.len();
        }
        (text, skel, frag, cncx, targets)
    }

    /// Records of the KF8 part: record 0 is the KF8 header, every index in it
    /// is relative to that record. `image_base` overrides first_image (combo).
    pub fn build_records(&self) -> Vec<Vec<u8>> {
        let (flow0, skel, frag, frag_cncx, targets) = self.layout();
        let mut text = flow0.clone();
        let mut flows = vec![(0u32, flow0.len() as u32)];
        for f in &self.flows {
            let s = text.len() as u32;
            text.extend(f.as_bytes());
            flows.push((s, text.len() as u32));
        }
        let mut records: Vec<Vec<u8>> = vec![Vec::new()];
        let chunks: Vec<&[u8]> = text.chunks(4096).collect();
        for (i, chunk) in chunks.iter().enumerate() {
            let mut rec = if self.compress {
                palmdoc_compress(chunk)
            } else {
                chunk.to_vec()
            };
            let next = chunks.get(i + 1).copied().unwrap_or(&[]);
            rec.extend(trailing_entries(self.extra_flags, next, i));
            records.push(rec);
        }
        let text_records = chunks.len();
        let first_non_book = records.len() as u32;
        let frag_index = records.len() as u32;
        records.extend(indx_records(
            &[
                (2, 1, 1, 0),
                (3, 1, 2, 0),
                (4, 1, 4, 0),
                (6, 2, 8, 0),
                (0, 0, 0, 1),
            ],
            1,
            &frag,
            self.per_record,
            &[frag_cncx.data],
        ));
        let skel_index = records.len() as u32;
        records.extend(indx_records(
            &[(1, 1, 3, 0), (6, 2, 12, 0), (0, 0, 0, 1)],
            1,
            &skel,
            self.per_record,
            &[],
        ));
        let ncx_index = if self.ncx.is_empty() {
            u32::MAX
        } else {
            let mut cncx = Cncx::default();
            let entries: Vec<RawEntry> = self
                .ncx
                .iter()
                .enumerate()
                .map(|(i, n)| {
                    let label = cncx.push(&n.title);
                    let (fid, off) = targets[&n.target];
                    let mut control = 0x01 | 0x04 | 0x08 | 0x80;
                    if n.parent.is_some() {
                        control |= 0x10;
                    }
                    let mut body = vec![control];
                    // Tag order in TAGX: 1, 3, 4, 21, 6.
                    let mut v = vec![0u64, label, n.level];
                    if let Some(p) = n.parent {
                        v.push(p);
                    }
                    v.extend([fid, off]);
                    body.extend(values(&v));
                    RawEntry {
                        key: format!("{i:02X}").into_bytes(),
                        body,
                    }
                })
                .collect();
            let at = records.len() as u32;
            records.extend(indx_records(
                &[
                    (1, 1, 1, 0),
                    (3, 1, 4, 0),
                    (4, 1, 8, 0),
                    (21, 1, 16, 0),
                    (6, 2, 128, 0),
                    (0, 0, 0, 1),
                ],
                1,
                &entries,
                self.per_record,
                &[cncx.data],
            ));
            at
        };
        let first_image = if self.images.is_empty() {
            u32::MAX
        } else {
            records.len() as u32
        };
        records.extend(self.images.iter().cloned());
        let fdst_index = records.len() as u32;
        let mut fdst = b"FDST".to_vec();
        fdst.extend(12u32.to_be_bytes());
        fdst.extend((flows.len() as u32).to_be_bytes());
        for (s, e) in &flows {
            fdst.extend(s.to_be_bytes());
            fdst.extend(e.to_be_bytes());
        }
        records.push(fdst);
        records.push(b"FLIS\0\0\0\x08".to_vec());
        records.push(b"FCIS\0\0\0\x14".to_vec());
        records.push(vec![0xE9, 0x8E, 0x0D, 0x0A]);
        records[0] = self.record0(
            text.len() as u32,
            text_records as u16,
            first_non_book,
            first_image,
            fdst_index,
            flows.len() as u32,
            ncx_index,
            frag_index,
            skel_index,
        );
        records
    }

    #[allow(clippy::too_many_arguments)]
    fn record0(
        &self,
        text_length: u32,
        record_count: u16,
        first_non_book: u32,
        first_image: u32,
        fdst: u32,
        fdst_count: u32,
        ncx: u32,
        frag: u32,
        skel: u32,
    ) -> Vec<u8> {
        let header_length: u32 = 0x108;
        let mut r = Vec::new();
        r.extend((if self.compress { 2u16 } else { 1u16 }).to_be_bytes());
        r.extend(0u16.to_be_bytes());
        r.extend(text_length.to_be_bytes());
        r.extend(record_count.to_be_bytes());
        r.extend(4096u16.to_be_bytes());
        r.extend(0u16.to_be_bytes()); // encryption
        r.extend(0u16.to_be_bytes());
        let mut m = vec![0u8; header_length as usize];
        let put32 = |m: &mut Vec<u8>, abs: usize, v: u32| {
            let o = abs - 16;
            m[o..o + 4].copy_from_slice(&v.to_be_bytes());
        };
        m[0..4].copy_from_slice(b"MOBI");
        put32(&mut m, 0x14, header_length);
        put32(&mut m, 0x18, 2);
        put32(&mut m, 0x1C, 65001);
        put32(&mut m, 0x20, 0x8765_4321);
        put32(&mut m, 0x24, 8);
        for abs in (0x28..0x50).step_by(4) {
            put32(&mut m, abs, u32::MAX);
        }
        put32(&mut m, 0x50, first_non_book);
        let exth = if self.exth.is_empty() {
            Vec::new()
        } else {
            exth_block(&self.exth)
        };
        let name_offset = 16 + header_length as usize + exth.len();
        put32(&mut m, 0x54, name_offset as u32);
        put32(&mut m, 0x58, self.full_name.len() as u32);
        put32(&mut m, 0x5C, 9);
        put32(&mut m, 0x68, 8);
        put32(&mut m, 0x6C, first_image);
        put32(&mut m, 0x80, if exth.is_empty() { 0 } else { 0x40 });
        put32(&mut m, 0xA4, u32::MAX);
        put32(&mut m, 0xA8, u32::MAX);
        put32(&mut m, 0xC0, fdst);
        put32(&mut m, 0xC4, fdst_count);
        m[0xF2 - 16..0xF4 - 16].copy_from_slice(&self.extra_flags.to_be_bytes());
        put32(&mut m, 0xF4, ncx);
        put32(&mut m, 0xF8, frag);
        put32(&mut m, 0xFC, skel);
        put32(&mut m, 0x100, u32::MAX);
        put32(&mut m, 0x104, u32::MAX);
        r.extend(m);
        r.extend(exth);
        r.extend(self.full_name.as_bytes());
        r.extend([0u8; 4]);
        r
    }

    /// A standalone KF8 (`.azw3`) file.
    pub fn build(&self) -> Vec<u8> {
        pdb(&self.full_name, &self.build_records())
    }
}

/// A combo file: the MOBI6 records of `mobi6` (images included), a `BOUNDARY`
/// record, then the KF8 records. EXTH 121 points at the KF8 record 0.
pub fn combo(mobi6: &MobiBuilder, kf8: &Kf8Builder) -> Vec<u8> {
    let mut m = clone_builder(mobi6);
    m.exth.push((121, 0u32.to_be_bytes().to_vec()));
    let n = m.build_records().len() as u32;
    m.exth.pop();
    m.exth.push((121, (n + 1).to_be_bytes().to_vec()));
    let mut records = m.build_records();
    records.push(b"BOUNDARY".to_vec());
    records.extend(kf8.build_records());
    pdb(&m.full_name, &records)
}

fn clone_builder(b: &MobiBuilder) -> MobiBuilder {
    MobiBuilder {
        html: b.html.clone(),
        encoding: b.encoding,
        compression: b.compression,
        extra_flags: b.extra_flags,
        full_name: b.full_name.clone(),
        exth: b.exth.clone(),
        version: b.version,
        encryption: b.encryption,
        images: b.images.clone(),
        record_size: b.record_size,
        huff: b.huff.clone(),
    }
}
