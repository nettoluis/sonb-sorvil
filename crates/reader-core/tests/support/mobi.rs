//! Minimal MOBI6 builder: PDB writer + record 0 (PalmDOC + MOBI header + EXTH)
//! + PalmDOC compressor + optional trailing entries / cp1252 / encryption.

use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Compression {
    None,
    PalmDoc,
}

/// Pre-built HUFF/CDIC compression: (HUFF record, CDIC records, encoded text records).
pub type HuffSetup = (Vec<u8>, Vec<Vec<u8>>, Vec<Vec<u8>>);

pub struct MobiBuilder {
    pub html: Vec<u8>,
    /// 65001 (UTF-8) or 1252.
    pub encoding: u32,
    pub compression: Compression,
    pub extra_flags: u16,
    pub full_name: String,
    pub exth: Vec<(u32, Vec<u8>)>,
    pub version: u32,
    pub encryption: u16,
    pub images: Vec<Vec<u8>>,
    pub record_size: usize,
    pub huff: Option<HuffSetup>,
}

impl MobiBuilder {
    pub fn new(html: &str) -> Self {
        MobiBuilder {
            html: html.as_bytes().to_vec(),
            encoding: 65001,
            compression: Compression::PalmDoc,
            extra_flags: 0,
            full_name: "Test Book".into(),
            exth: Vec::new(),
            version: 6,
            encryption: 0,
            images: Vec::new(),
            record_size: 4096,
            huff: None,
        }
    }

    pub fn exth_str(mut self, kind: u32, value: &str) -> Self {
        self.exth.push((kind, value.as_bytes().to_vec()));
        self
    }

    pub fn exth_u32(mut self, kind: u32, value: u32) -> Self {
        self.exth.push((kind, value.to_be_bytes().to_vec()));
        self
    }

    fn text_records(&self) -> Vec<Vec<u8>> {
        if let Some((_, _, recs)) = &self.huff {
            return recs
                .iter()
                .map(|r| {
                    let mut r = r.clone();
                    r.extend(trailing_entries(self.extra_flags, &[], 0));
                    r
                })
                .collect();
        }
        let chunks: Vec<&[u8]> = self.html.chunks(self.record_size).collect();
        let mut out = Vec::new();
        for (i, chunk) in chunks.iter().enumerate() {
            let mut rec = match self.compression {
                Compression::None => chunk.to_vec(),
                Compression::PalmDoc => palmdoc_compress(chunk),
            };
            let next = chunks.get(i + 1).copied().unwrap_or(&[]);
            rec.extend(trailing_entries(self.extra_flags, next, i));
            out.push(rec);
        }
        out
    }

    pub fn build(&self) -> Vec<u8> {
        pdb(&self.full_name, &self.build_records())
    }

    /// The PDB records (record 0 first), without the PDB wrapper.
    pub fn build_records(&self) -> Vec<Vec<u8>> {
        let text = self.text_records();
        let mut records: Vec<Vec<u8>> = vec![Vec::new()]; // record 0 placeholder
        records.extend(text.iter().cloned());
        let mut huff_offset = 0u32;
        let mut huff_count = 0u32;
        if let Some((huff, cdics, _)) = &self.huff {
            huff_offset = records.len() as u32;
            huff_count = 1 + cdics.len() as u32;
            records.push(huff.clone());
            records.extend(cdics.iter().cloned());
        }
        let first_non_book = records.len() as u32;
        let first_image = if self.images.is_empty() {
            u32::MAX
        } else {
            records.len() as u32
        };
        records.extend(self.images.iter().cloned());
        records.push(b"FLIS\0\0\0\x08".to_vec());
        records.push(vec![0xE9, 0x8E, 0x0D, 0x0A]); // EOF record

        let text_length: usize = if self.huff.is_some() {
            text.len() * self.record_size
        } else {
            self.html.len()
        };
        records[0] = self.record0(
            text_length as u32,
            text.len() as u16,
            first_non_book,
            first_image,
            huff_offset,
            huff_count,
        );
        records
    }

    fn record0(
        &self,
        text_length: u32,
        record_count: u16,
        first_non_book: u32,
        first_image: u32,
        huff_offset: u32,
        huff_count: u32,
    ) -> Vec<u8> {
        let header_length: u32 = 0xE8;
        let compression: u16 = if self.huff.is_some() {
            17480
        } else {
            match self.compression {
                Compression::None => 1,
                Compression::PalmDoc => 2,
            }
        };
        let mut r = Vec::new();
        r.extend(compression.to_be_bytes());
        r.extend(0u16.to_be_bytes());
        r.extend(text_length.to_be_bytes());
        r.extend(record_count.to_be_bytes());
        r.extend((self.record_size as u16).to_be_bytes());
        r.extend(self.encryption.to_be_bytes());
        r.extend(0u16.to_be_bytes());
        // MOBI header: 0xE8 bytes starting at 16, filled with 0xFF then set fields.
        let mut m = vec![0u8; header_length as usize];
        let put32 = |m: &mut Vec<u8>, abs: usize, v: u32| {
            let o = abs - 16;
            m[o..o + 4].copy_from_slice(&v.to_be_bytes());
        };
        m[0..4].copy_from_slice(b"MOBI");
        put32(&mut m, 0x14, header_length);
        put32(&mut m, 0x18, 2); // mobi type: book
        put32(&mut m, 0x1C, self.encoding);
        put32(&mut m, 0x20, 0x1234_5678);
        put32(&mut m, 0x24, self.version);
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
        put32(&mut m, 0x5C, 9); // locale: English
        put32(&mut m, 0x68, self.version);
        put32(&mut m, 0x6C, first_image);
        put32(&mut m, 0x70, huff_offset);
        put32(&mut m, 0x74, huff_count);
        put32(&mut m, 0x80, if exth.is_empty() { 0 } else { 0x40 });
        put32(&mut m, 0xA4, u32::MAX);
        put32(&mut m, 0xA8, u32::MAX); // DRM offset
        m[0xC0 - 16..0xC2 - 16].copy_from_slice(&1u16.to_be_bytes());
        m[0xC2 - 16..0xC4 - 16].copy_from_slice(&record_count.to_be_bytes());
        m[0xF2 - 16..0xF4 - 16].copy_from_slice(&self.extra_flags.to_be_bytes());
        put32(&mut m, 0xF4, u32::MAX);
        r.extend(m);
        r.extend(exth);
        r.extend(self.full_name.as_bytes());
        r.extend([0u8; 4]);
        r
    }
}

pub fn exth_block(records: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let mut body = Vec::new();
    for (kind, value) in records {
        body.extend(kind.to_be_bytes());
        body.extend((value.len() as u32 + 8).to_be_bytes());
        body.extend(value);
    }
    let mut out = b"EXTH".to_vec();
    out.extend((body.len() as u32 + 12).to_be_bytes());
    out.extend((records.len() as u32).to_be_bytes());
    out.extend(body);
    while !out.len().is_multiple_of(4) {
        out.push(0);
    }
    out
}

/// Assembles a PDB file from records.
pub fn pdb(name: &str, records: &[Vec<u8>]) -> Vec<u8> {
    let mut out = vec![0u8; 78];
    let n = name.as_bytes();
    out[..n.len().min(31)].copy_from_slice(&n[..n.len().min(31)]);
    out[60..68].copy_from_slice(b"BOOKMOBI");
    out[76..78].copy_from_slice(&(records.len() as u16).to_be_bytes());
    let mut offset = 78 + records.len() * 8 + 2;
    for (i, r) in records.iter().enumerate() {
        out.extend((offset as u32).to_be_bytes());
        out.extend(((i as u32) * 2).to_be_bytes()); // attributes + unique id
        offset += r.len();
    }
    out.extend([0u8; 2]);
    for r in records {
        out.extend(r);
    }
    out
}

/// Backward-encoded varint (high bit marks the first byte).
fn backward_varint(value: usize) -> Vec<u8> {
    let mut groups = Vec::new();
    let mut v = value;
    loop {
        groups.push((v & 0x7F) as u8);
        v >>= 7;
        if v == 0 {
            break;
        }
    }
    groups.reverse();
    groups[0] |= 0x80;
    groups
}

/// Trailing entries for one record: the multibyte entry (bit 0) innermost, then one
/// entry per set bit 1..15 (bit 1 outermost, at the very end).
pub fn trailing_entries(flags: u16, next_chunk: &[u8], record_index: usize) -> Vec<u8> {
    let mut out = Vec::new();
    if flags & 1 != 0 {
        let overlap = next_chunk
            .iter()
            .take(3)
            .take_while(|b| *b & 0xC0 == 0x80)
            .count();
        out.extend(&next_chunk[..overlap]);
        out.push(overlap as u8);
    }
    for bit in (1..16).rev() {
        if flags & (1 << bit) != 0 {
            // Vary payload sizes to exercise multi-byte varints.
            let payload_len = (record_index * 37 + bit * 11) % 180;
            let payload: Vec<u8> = (0..payload_len)
                .map(|k| (k * 7 + bit) as u8 | 0x80)
                .collect();
            let mut size = payload_len + 1;
            if backward_varint(size).len() > 1 {
                size = payload_len + backward_varint(payload_len + 2).len();
            }
            out.extend(payload);
            out.extend(backward_varint(size));
        }
    }
    out
}

fn needs_escape(b: u8) -> bool {
    (0x01..=0x08).contains(&b) || b >= 0x80
}

/// Greedy PalmDOC (LZ77) compressor for one record.
pub fn palmdoc_compress(input: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut positions: HashMap<[u8; 3], Vec<usize>> = HashMap::new();
    let mut i = 0;
    let index = |positions: &mut HashMap<[u8; 3], Vec<usize>>, from: usize, to: usize| {
        for p in from..to {
            if p + 3 <= input.len() {
                positions
                    .entry([input[p], input[p + 1], input[p + 2]])
                    .or_default()
                    .push(p);
            }
        }
    };
    while i < input.len() {
        let mut best = (0usize, 0usize); // (len, dist)
        if i + 3 <= input.len() {
            if let Some(cands) = positions.get(&[input[i], input[i + 1], input[i + 2]]) {
                for &start in cands.iter().rev().take(32) {
                    let dist = i - start;
                    if dist == 0 || dist > 2047 {
                        continue;
                    }
                    let mut l = 0;
                    while l < 10 && i + l < input.len() && input[start + l] == input[i + l] {
                        l += 1;
                    }
                    if l > best.0 {
                        best = (l, dist);
                    }
                }
            }
        }
        if best.0 >= 3 {
            let v = (best.1 << 3) | (best.0 - 3);
            out.push(0x80 | (v >> 8) as u8);
            out.push(v as u8);
            index(&mut positions, i, i + best.0);
            i += best.0;
            continue;
        }
        let c = input[i];
        if c == b' ' && i + 1 < input.len() && (0x40..=0x7F).contains(&input[i + 1]) {
            out.push(input[i + 1] ^ 0x80);
            index(&mut positions, i, i + 2);
            i += 2;
            continue;
        }
        if !needs_escape(c) {
            out.push(c);
            index(&mut positions, i, i + 1);
            i += 1;
            continue;
        }
        let mut n = 1;
        while n < 8 && i + n < input.len() && needs_escape(input[i + n]) {
            n += 1;
        }
        out.push(n as u8);
        out.extend(&input[i..i + n]);
        index(&mut positions, i, i + n);
        i += n;
    }
    out
}

/// Builds an HTML template with filepos references: `{{T:name}}` marks a target
/// position, `{{F:name}}` becomes the 10-digit byte offset of that target.
pub fn resolve_filepos(template: &str) -> String {
    // Pass 1: compute target offsets with F placeholders replaced by 10 chars.
    let mut targets: HashMap<String, usize> = HashMap::new();
    let mut out_len = 0usize;
    let mut rest = template;
    while let Some(start) = rest.find("{{") {
        out_len += start;
        let end = rest[start..].find("}}").unwrap() + start;
        let tag = &rest[start + 2..end];
        if let Some(name) = tag.strip_prefix("T:") {
            targets.insert(name.to_string(), out_len);
        } else {
            out_len += 10;
        }
        rest = &rest[end + 2..];
    }
    // Pass 2: substitute.
    let mut out = String::new();
    let mut rest = template;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let end = rest[start..].find("}}").unwrap() + start;
        let tag = &rest[start + 2..end];
        if let Some(name) = tag.strip_prefix("F:") {
            out.push_str(&format!("{:010}", targets[name]));
        }
        rest = &rest[end + 2..];
    }
    out.push_str(rest);
    out
}

// ---------------------------------------------------------------------------
// HUFF/CDIC — tables built by hand from the format description (MobileRead
// wiki). NOTE: lower-confidence coverage: only kindlegen produces this format,
// and these tables were written by us from the spec, so the test checks that
// the decoder follows *our reading* of the spec (cache table, base table,
// global phrase indices, recursive phrases, multiple CDIC records), not
// compatibility with real kindlegen output.
//
// Code (MSB first):  "1" → phrase 0, "01" → phrase 1,
//                    "000000001" → phrase 2, "000000000" → phrase 3.
// Index formula: (maxcode - code) >> (32 - len), so the stored max code for a
// length is `first global index of that length + largest code value`.
// ---------------------------------------------------------------------------

pub fn huff_record() -> Vec<u8> {
    let mut cache = [0u32; 256];
    for (b, slot) in cache.iter_mut().enumerate() {
        *slot = if b >= 0x80 {
            // len 1, terminal, max = 0 (first index) + 1 (code value)
            1 | 0x80 | (1 << 8)
        } else if b >= 0x40 {
            // len 2, terminal, max = 1 + 1
            2 | 0x80 | (2 << 8)
        } else {
            // not terminal: start at len 8 and refine via the base table
            8
        };
    }
    let mut base = [0u32; 64];
    // (min, max) per length 1..=32 at index 2*(len-1).
    base[2 * 7] = 1; // len 8: min code 1 → every code starting 0x00 is longer
    base[2 * 8] = 0; // len 9: min 0
    base[2 * 8 + 1] = 3; // len 9: max = 2 (first index) + 1 (largest code)
    let mut rec = b"HUFF".to_vec();
    rec.extend(24u32.to_be_bytes()); // header length
    rec.extend(24u32.to_be_bytes()); // cache table offset (BE)
    rec.extend((24u32 + 1024).to_be_bytes()); // base table offset (BE)
    rec.extend(24u32.to_le_bytes()); // same offsets, little-endian copies
    rec.extend((24u32 + 1024).to_le_bytes());
    for v in cache {
        rec.extend(v.to_be_bytes());
    }
    for v in base {
        rec.extend(v.to_be_bytes());
    }
    rec
}

pub fn cdic_record(total: u32, bits: u32, phrases: &[(&[u8], bool)]) -> Vec<u8> {
    let mut offsets = Vec::new();
    let mut data = Vec::new();
    let table_len = phrases.len() * 2;
    for (bytes, literal) in phrases {
        offsets.push((table_len + data.len()) as u16);
        let flag = if *literal { 0x8000u16 } else { 0 };
        data.extend((flag | bytes.len() as u16).to_be_bytes());
        data.extend(*bytes);
    }
    let mut rec = b"CDIC".to_vec();
    rec.extend(16u32.to_be_bytes());
    rec.extend(total.to_be_bytes());
    rec.extend(bits.to_be_bytes());
    for o in offsets {
        rec.extend(o.to_be_bytes());
    }
    rec.extend(data);
    rec
}

/// Packs phrase indices with the code above (zero padding at the end).
pub fn huff_encode(indices: &[usize]) -> Vec<u8> {
    let codes: [(u32, u32); 4] = [(0b1, 1), (0b01, 2), (0b000000001, 9), (0b000000000, 9)];
    let mut bits: Vec<bool> = Vec::new();
    for &i in indices {
        let (code, len) = codes[i];
        for k in (0..len).rev() {
            bits.push(code >> k & 1 == 1);
        }
    }
    bits.chunks(8)
        .map(|c| {
            c.iter()
                .enumerate()
                .fold(0u8, |acc, (k, &b)| acc | (u8::from(b) << (7 - k)))
        })
        .collect()
}

pub fn huff_tables() -> (Vec<u8>, Vec<Vec<u8>>) {
    // Phrase 3 is itself Huffman-coded: [0, 1, 2] → "<p>Hello world</p>".
    let recursive = huff_encode(&[0, 1, 2]);
    let cdic1 = cdic_record(4, 1, &[(b"<p>", true), (b"Hello ", true)]);
    let cdic2 = cdic_record(4, 1, &[(b"world</p>", true), (&recursive, false)]);
    (huff_record(), vec![cdic1, cdic2])
}
