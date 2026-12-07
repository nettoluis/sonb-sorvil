//! Palm database (PDB) container: header + record list. Records are read on demand.

use std::fs::File;
use std::io::{Cursor, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Mutex;

use crate::error::malformed;
use crate::limits::MAX_PDB_RECORD;
use crate::util::{be_u16, be_u32};
use crate::ReaderError;

/// Anything the PDB can read records from.
pub trait ReadSeek: Read + Seek + Send {}
impl<T: Read + Seek + Send> ReadSeek for T {}

const HEADER_LEN: u64 = 78;

/// A parsed Palm database. `Send + Sync`.
pub struct Pdb {
    name: String,
    type_creator: [u8; 8],
    /// `[start, end)` byte range of every record.
    records: Vec<(u64, u64)>,
    reader: Mutex<Box<dyn ReadSeek>>,
    file_len: u64,
}

impl std::fmt::Debug for Pdb {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pdb")
            .field("name", &self.name)
            .field("records", &self.records.len())
            .finish()
    }
}

impl Pdb {
    pub fn open(path: &Path) -> Result<Pdb, ReaderError> {
        let file = File::open(path)?;
        let len = file.metadata()?.len();
        Pdb::from_reader(Box::new(file), len)
    }

    pub fn from_bytes(data: Vec<u8>) -> Result<Pdb, ReaderError> {
        let len = data.len() as u64;
        Pdb::from_reader(Box::new(Cursor::new(data)), len)
    }

    pub fn from_reader(mut reader: Box<dyn ReadSeek>, file_len: u64) -> Result<Pdb, ReaderError> {
        if file_len < HEADER_LEN {
            return Err(malformed("truncated PDB header"));
        }
        let mut header = [0u8; HEADER_LEN as usize];
        reader.seek(SeekFrom::Start(0))?;
        reader
            .read_exact(&mut header)
            .map_err(|_| malformed("truncated PDB header"))?;
        let name_bytes = header.get(..32).unwrap_or(&[]);
        let name_end = name_bytes.iter().position(|&b| b == 0).unwrap_or(32);
        let name = String::from_utf8_lossy(name_bytes.get(..name_end).unwrap_or(&[])).into_owned();
        let mut type_creator = [0u8; 8];
        type_creator.copy_from_slice(header.get(60..68).unwrap_or(&[0; 8]));
        let count = usize::from(be_u16(&header, 76).unwrap_or(0));
        if count == 0 {
            return Err(malformed("PDB has no records"));
        }
        let table_len = count as u64 * 8;
        if HEADER_LEN + table_len > file_len {
            return Err(malformed("truncated PDB record table"));
        }
        let mut table = vec![0u8; count * 8];
        reader
            .read_exact(&mut table)
            .map_err(|_| malformed("truncated PDB record table"))?;
        let mut offsets = Vec::with_capacity(count);
        for i in 0..count {
            let off = u64::from(be_u32(&table, i * 8).unwrap_or(0));
            if off < HEADER_LEN + table_len {
                return Err(malformed(format!("PDB record {i} offset out of range")));
            }
            if offsets.last().is_some_and(|&prev| off < prev) {
                return Err(malformed("PDB record offsets not ascending"));
            }
            offsets.push(off);
        }
        // Offsets past the end of the file (truncated download) are kept: those
        // records fail with `Malformed` only when read, so a book whose text is
        // intact still opens and a truncated KF8 is still recognized as KF8.
        let records = offsets
            .iter()
            .enumerate()
            .map(|(i, &start)| {
                let end = offsets.get(i + 1).copied().unwrap_or(file_len.max(start));
                (start, end)
            })
            .collect();
        Ok(Pdb {
            name,
            type_creator,
            records,
            reader: Mutex::new(reader),
            file_len,
        })
    }

    /// Database name (first 32 bytes of the header).
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Type + creator, e.g. `BOOKMOBI`.
    pub fn type_creator(&self) -> &[u8; 8] {
        &self.type_creator
    }

    pub fn record_count(&self) -> usize {
        self.records.len()
    }

    pub fn file_len(&self) -> u64 {
        self.file_len
    }

    pub fn record_len(&self, index: usize) -> Option<u64> {
        self.records.get(index).map(|&(s, e)| e.saturating_sub(s))
    }

    /// Reads record `index`.
    pub fn record(&self, index: usize) -> Result<Vec<u8>, ReaderError> {
        let &(start, end) = self
            .records
            .get(index)
            .ok_or_else(|| ReaderError::NotFound(format!("record {index}")))?;
        if end > self.file_len {
            return Err(malformed(format!("record {index} truncated")));
        }
        let len = end.saturating_sub(start);
        if len > MAX_PDB_RECORD {
            return Err(ReaderError::TooLarge);
        }
        let mut buf = vec![0u8; usize::try_from(len).map_err(|_| ReaderError::TooLarge)?];
        let mut reader = self
            .reader
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        reader.seek(SeekFrom::Start(start))?;
        reader
            .read_exact(&mut buf)
            .map_err(|_| malformed(format!("record {index} truncated")))?;
        Ok(buf)
    }
}
