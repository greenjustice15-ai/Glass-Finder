//! Record batches: file and folder metadata in a fixed columnar layout.
//!
//! ```text
//! u32 n                         records
//! u64[n] record   u16[n] sequence   u8[n] flags (bit 0: folder)
//! u64[n] size   u64[n] modified   u64[n] created   u64[n] accessed
//! u32[n] attributes   u16[n] name count
//! u32 m                         names in total (sum of the name counts)
//! u64[m] parent reference   u16[m] name length in bytes
//! u8[..] the names (WTF-8), back to back
//! ```
//!
//! Every array is read in one pass with no per-record framing, so a batch
//! of thousands of records costs a few copies.

use crate::{ProtocolError, Reader, Writer};

/// Bytes per record in the fixed arrays.
const FIXED: usize = 8 + 2 + 1 + 4 * 8 + 4 + 2;
/// Bytes per name in the fixed arrays.
const FIXED_NAME: usize = 8 + 2;
/// Longest name in bytes (255 UTF-16 units as WTF-8).
const MAX_NAME: usize = 765;

/// One name of a file or folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordName {
    /// The parent folder's NTFS file reference (record in the low 48 bits,
    /// sequence above).
    pub parent: u64,
    /// The name, WTF-8 (UTF-8 that may hold unpaired surrogates).
    pub name: Vec<u8>,
}

/// A file or folder as the service read it from the MFT.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Record {
    /// MFT record number.
    pub record: u64,
    /// Sequence number of the record.
    pub sequence: u16,
    /// True for a folder.
    pub folder: bool,
    /// Size of the unnamed data stream.
    pub size: u64,
    /// Date modified (FILETIME).
    pub modified: u64,
    /// Date created (FILETIME).
    pub created: u64,
    /// Date accessed (FILETIME).
    pub accessed: u64,
    /// Windows file attributes.
    pub attributes: u32,
    /// Names, primary first.
    pub names: Vec<RecordName>,
}

/// Encodes records into a batch.
///
/// # Panics
///
/// When a name is longer than 765 bytes or a record has more than 65 535
/// names (neither is possible on NTFS).
pub fn encode_records(records: &[Record]) -> Vec<u8> {
    let names: usize = records.iter().map(|r| r.names.len()).sum();
    let name_bytes: usize = records
        .iter()
        .flat_map(|r| &r.names)
        .map(|n| n.name.len())
        .sum();
    let mut w = Writer(Vec::with_capacity(
        8 + records.len() * FIXED + names * FIXED_NAME + name_bytes,
    ));
    w.u32(records.len() as u32);
    for r in records {
        w.u64(r.record);
    }
    for r in records {
        w.u16(r.sequence);
    }
    for r in records {
        w.u8(u8::from(r.folder));
    }
    for r in records {
        w.u64(r.size);
    }
    for r in records {
        w.u64(r.modified);
    }
    for r in records {
        w.u64(r.created);
    }
    for r in records {
        w.u64(r.accessed);
    }
    for r in records {
        w.u32(r.attributes);
    }
    for r in records {
        w.u16(u16::try_from(r.names.len()).expect("at most 65535 names"));
    }
    w.u32(names as u32);
    for n in records.iter().flat_map(|r| &r.names) {
        w.u64(n.parent);
    }
    for n in records.iter().flat_map(|r| &r.names) {
        assert!(n.name.len() <= MAX_NAME, "name too long");
        w.u16(n.name.len() as u16);
    }
    for n in records.iter().flat_map(|r| &r.names) {
        w.0.extend_from_slice(&n.name);
    }
    w.0
}

/// Decodes a batch.
///
/// # Errors
///
/// [`ProtocolError::Malformed`] when the arrays do not fit the buffer or
/// each other.
pub fn decode_records(buf: &[u8]) -> Result<Vec<Record>, ProtocolError> {
    let bad = ProtocolError::Malformed("record batch");
    let mut r = Reader::new(buf, "record batch");
    let n = r.u32()? as usize;
    if n.checked_mul(FIXED).is_none_or(|b| b > r.remaining()) {
        return Err(bad);
    }
    let mut out: Vec<Record> = (0..n).map(|_| Record::default()).collect();
    for rec in &mut out {
        rec.record = r.u64()?;
    }
    for rec in &mut out {
        rec.sequence = r.u16()?;
    }
    for rec in &mut out {
        rec.folder = r.u8()? & 1 != 0;
    }
    for rec in &mut out {
        rec.size = r.u64()?;
    }
    for rec in &mut out {
        rec.modified = r.u64()?;
    }
    for rec in &mut out {
        rec.created = r.u64()?;
    }
    for rec in &mut out {
        rec.accessed = r.u64()?;
    }
    for rec in &mut out {
        rec.attributes = r.u32()?;
    }
    let mut counts = Vec::with_capacity(n);
    for _ in 0..n {
        counts.push(r.u16()? as usize);
    }
    let m = r.u32()? as usize;
    if counts.iter().sum::<usize>() != m
        || m.checked_mul(FIXED_NAME).is_none_or(|b| b > r.remaining())
    {
        return Err(bad);
    }
    let mut parents = Vec::with_capacity(m);
    for _ in 0..m {
        parents.push(r.u64()?);
    }
    let mut lens = Vec::with_capacity(m);
    for _ in 0..m {
        let l = r.u16()? as usize;
        if l > MAX_NAME {
            return Err(bad);
        }
        lens.push(l);
    }
    if lens.iter().sum::<usize>() != r.remaining() {
        return Err(bad);
    }
    let mut k = 0;
    for (rec, &count) in out.iter_mut().zip(&counts) {
        rec.names.reserve_exact(count);
        for _ in 0..count {
            rec.names.push(RecordName {
                parent: parents[k],
                name: r.take(lens[k])?.to_vec(),
            });
            k += 1;
        }
    }
    r.end()?;
    Ok(out)
}
