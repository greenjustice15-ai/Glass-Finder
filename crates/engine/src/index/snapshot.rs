//! The index on disk (`docs/ARCHITECTURE.md`, section 3.5; M1.7).
//!
//! One file holds a [`Store`], optionally its [`SortIndex`], and one record
//! per indexed volume. [`save`] writes it next to the old one and swaps it in
//! with a rename, keeping the previous file as the backup; [`load`] reads it
//! back in a few large sequential reads and checks every part.
//!
//! # Format (version 1, little-endian)
//!
//! | Offset | Field |
//! |---|---|
//! | 0 | magic `GFDB\r\n\x1a\n` |
//! | 8 | format version `u32` |
//! | 12 | flags `u32` (0; bit 0 is reserved for compressed sections) |
//! | 16 | header length `u32`, checksum included |
//! | 20 | section count `u32` |
//! | 24 | volume count `u32` |
//! | 28 | column settings `u32` (bit 0 size, 1 date modified, 2 date created, 3 date accessed, 4 attributes) |
//! | 32 | entry count `u64` |
//! | 40 | end of the ordered name region `u64` |
//! | 48 | dead name bytes `u64` |
//! | 56 | when it was saved, FILETIME `u64` |
//! | 64 | writer, 32 bytes of UTF-8 padded with zeros |
//! | 96 | volume records: name, path and file system (each a `u16` length and UTF-8), serial `u32`, USN journal id `u64`, checkpoint USN `i64`, MFT record count `u64`, last scan FILETIME `u64` |
//! | | section table: per section id `u32`, 0 `u32`, offset `u64`, length `u64`, XXH3-64 of its bytes `u64` |
//! | | XXH3-64 of the header bytes before it `u64` |
//!
//! The sections follow the header, one per column ([`section`]), each the
//! column's values in id order. Derived data (live count, roots, parent order
//! breaks, the children index) is recomputed on load. Unknown section ids are
//! skipped, so a later version can add sections without a format change.

use crate::index::store::{ColumnConfig, Store, StoreParts};
use crate::results::{SortIndex, SortParts};
use crate::source::crawler::filetime;
use std::fmt;
use std::fs::{self, File};
use std::hash::Hasher;
use std::io::{self, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use twox_hash::XxHash3_64;

/// The file's first bytes.
pub const MAGIC: [u8; 8] = *b"GFDB\r\n\x1a\n";

/// The format version this code writes and reads.
pub const FORMAT_VERSION: u32 = 1;

/// The snapshot's file name in an instance folder.
pub const FILE_NAME: &str = "Index.gfdb";

const FIXED_HEADER: usize = 96;
const WRITER_BYTES: usize = 32;
const TABLE_ROW: usize = 32;
/// Headers larger than this are not snapshots (it bounds the allocation).
const MAX_HEADER: u64 = 1 << 20;
/// Values per write when converting a column to little-endian bytes.
const CHUNK: usize = 1 << 16;

/// Section ids.
pub mod section {
    /// Name offsets, `u32` per entry.
    pub const NAME_OFFSETS: u32 = 1;
    /// The name pool, bytes.
    pub const NAME_POOL: u32 = 2;
    /// Parent ids, `u32` per entry.
    pub const PARENTS: u32 = 3;
    /// Flags, `u16` per entry.
    pub const FLAGS: u32 = 4;
    /// Ids whose names lie outside the ordered region, `u32`, ascending.
    pub const NAMES_OUT_OF_ORDER: u32 = 5;
    /// MFT sequence numbers, `u16` per entry (stores built from NTFS only).
    pub const MFT_SEQUENCE: u32 = 6;
    /// MFT record numbers, `u32` per entry (stores built from NTFS only;
    /// written since M1.7).
    pub const MFT_RECORD: u32 = 7;
    /// Size, `u64` per entry.
    pub const SIZE: u32 = 10;
    /// Date modified, `u64` per entry.
    pub const DATE_MODIFIED: u32 = 11;
    /// Date created, `u64` per entry.
    pub const DATE_CREATED: u32 = 12;
    /// Date accessed, `u64` per entry.
    pub const DATE_ACCESSED: u32 = 13;
    /// Attributes, `u32` per entry.
    pub const ATTRIBUTES: u32 = 14;
    // Sections 20 to 22 held the sort data before M1.4 (name ties by id, no
    // size or date order). They are skipped as unknown: such a file loads
    // without sort data, which is then built once.
    /// Sort data: live ids in name order, `u32`.
    pub const SORT_NAME_ORDER: u32 = 30;
    /// Sort data: name rank per entry, `u32`.
    pub const SORT_NAME_RANK: u32 = 31;
    /// Sort data: live ids in path order, `u32`.
    pub const SORT_PATH_ORDER: u32 = 32;
    /// Sort data: live ids in size order, `u32` (stores with a size column).
    pub const SORT_SIZE_ORDER: u32 = 33;
    /// Sort data: live ids in date-modified order, `u32` (stores with that
    /// column).
    pub const SORT_DATE_ORDER: u32 = 34;
}

/// What the snapshot records about one indexed volume or crawled root. The
/// USN and MFT fields stay 0 for crawled roots until the NTFS source (M1.5)
/// and the service (M1.6) fill them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VolumeRecord {
    /// The root's name in the index, for example `C:`.
    pub name: String,
    /// Where it was read from, for example `C:\` or a volume GUID path.
    pub path: String,
    /// File system name, for example `NTFS`; empty if unknown.
    pub file_system: String,
    /// Volume serial number; 0 if unknown.
    pub serial: u32,
    /// USN journal id.
    pub usn_journal_id: u64,
    /// USN up to which the index includes the journal's changes.
    pub checkpoint_usn: i64,
    /// MFT record count.
    pub mft_records: u64,
    /// When it was last scanned (FILETIME).
    pub last_scan: u64,
}

/// A loaded snapshot.
#[derive(Debug)]
pub struct Snapshot {
    /// The index.
    pub store: Store,
    /// Its sort data, if it was saved.
    pub sort: Option<SortIndex>,
    /// The volumes it covers.
    pub volumes: Vec<VolumeRecord>,
    /// When it was saved (FILETIME).
    pub saved: u64,
    /// The program that wrote it.
    pub writer: String,
    /// The file's size in bytes.
    pub file_bytes: u64,
}

/// Why a snapshot could not be loaded.
#[derive(Debug)]
pub enum SnapshotError {
    /// Reading failed (including a missing file).
    Io(io::Error),
    /// The file does not start like a snapshot.
    NotASnapshot,
    /// Written in a format version this code does not read.
    Version(u32),
    /// A checksum did not match: the header or the named section.
    Checksum(&'static str),
    /// The parts do not fit together.
    Corrupt(&'static str),
}

impl fmt::Display for SnapshotError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "cannot read the snapshot: {e}"),
            Self::NotASnapshot => f.write_str("not a Glass Finder index file"),
            Self::Version(v) => write!(f, "index file format {v} is not supported"),
            Self::Checksum(part) => write!(f, "index file damaged: checksum of {part}"),
            Self::Corrupt(what) => write!(f, "index file damaged: {what}"),
        }
    }
}

impl std::error::Error for SnapshotError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(e) => Some(e),
            _ => None,
        }
    }
}

impl From<io::Error> for SnapshotError {
    fn from(e: io::Error) -> Self {
        if e.kind() == io::ErrorKind::UnexpectedEof {
            Self::Corrupt("file shorter than its header says")
        } else {
            Self::Io(e)
        }
    }
}

/// `Index.backup.gfdb` for `Index.gfdb`: where [`save`] keeps the previous file.
pub fn backup_path(path: &Path) -> PathBuf {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let name = match path.extension() {
        Some(ext) => format!("{stem}.backup.{}", ext.to_string_lossy()),
        None => format!("{stem}.backup"),
    };
    path.with_file_name(name)
}

fn temp_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".tmp");
    path.with_file_name(name)
}

// ----- writing ---------------------------------------------------------------

enum Payload<'a> {
    U8(&'a [u8]),
    U16(&'a [u16]),
    U32(&'a [u32]),
    U64(&'a [u64]),
}

impl Payload<'_> {
    fn byte_len(&self) -> u64 {
        (match self {
            Self::U8(v) => v.len(),
            Self::U16(v) => v.len() * 2,
            Self::U32(v) => v.len() * 4,
            Self::U64(v) => v.len() * 8,
        }) as u64
    }

    /// Writes the bytes and returns their checksum.
    fn write(&self, w: &mut impl Write) -> io::Result<u64> {
        let mut hash = XxHash3_64::new();
        let mut out = |bytes: &[u8]| {
            hash.write(bytes);
            w.write_all(bytes)
        };
        match self {
            Self::U8(v) => out(v)?,
            Self::U16(v) => write_le(v, |x, b| b.extend_from_slice(&x.to_le_bytes()), &mut out)?,
            Self::U32(v) => write_le(v, |x, b| b.extend_from_slice(&x.to_le_bytes()), &mut out)?,
            Self::U64(v) => write_le(v, |x, b| b.extend_from_slice(&x.to_le_bytes()), &mut out)?,
        }
        Ok(hash.finish())
    }
}

fn write_le<T: Copy>(
    values: &[T],
    put: impl Fn(T, &mut Vec<u8>),
    out: &mut impl FnMut(&[u8]) -> io::Result<()>,
) -> io::Result<()> {
    let mut buf = Vec::with_capacity(CHUNK * size_of::<T>());
    for chunk in values.chunks(CHUNK) {
        buf.clear();
        for &x in chunk {
            put(x, &mut buf);
        }
        out(&buf)?;
    }
    Ok(())
}

fn config_bits(c: ColumnConfig) -> u32 {
    u32::from(c.size)
        | u32::from(c.date_modified) << 1
        | u32::from(c.date_created) << 2
        | u32::from(c.date_accessed) << 3
        | u32::from(c.attributes) << 4
}

fn config_from_bits(bits: u32) -> Option<ColumnConfig> {
    (bits < 32).then_some(ColumnConfig {
        size: bits & 1 != 0,
        date_modified: bits & 2 != 0,
        date_created: bits & 4 != 0,
        date_accessed: bits & 8 != 0,
        attributes: bits & 16 != 0,
    })
}

fn put_str(out: &mut Vec<u8>, s: &str) {
    let bytes = &s.as_bytes()[..s.len().min(usize::from(u16::MAX))];
    out.extend_from_slice(&(bytes.len() as u16).to_le_bytes());
    out.extend_from_slice(bytes);
}

struct TableRow {
    id: u32,
    offset: u64,
    length: u64,
    checksum: u64,
}

fn header(
    store: &Store,
    volumes: &[VolumeRecord],
    table: &[TableRow],
    saved: u64,
    header_len: u32,
) -> Vec<u8> {
    let mut h = Vec::with_capacity(header_len as usize);
    h.extend_from_slice(&MAGIC);
    h.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
    h.extend_from_slice(&0u32.to_le_bytes());
    h.extend_from_slice(&header_len.to_le_bytes());
    h.extend_from_slice(&(table.len() as u32).to_le_bytes());
    h.extend_from_slice(&(volumes.len() as u32).to_le_bytes());
    h.extend_from_slice(&config_bits(store.config()).to_le_bytes());
    h.extend_from_slice(&(store.len() as u64).to_le_bytes());
    h.extend_from_slice(&(store.ordered_name_end() as u64).to_le_bytes());
    h.extend_from_slice(&(store.dead_name_bytes() as u64).to_le_bytes());
    h.extend_from_slice(&saved.to_le_bytes());
    let mut writer = [0u8; WRITER_BYTES];
    let w = concat!("gf-engine ", env!("CARGO_PKG_VERSION")).as_bytes();
    let n = w.len().min(WRITER_BYTES);
    writer[..n].copy_from_slice(&w[..n]);
    h.extend_from_slice(&writer);
    debug_assert_eq!(h.len(), FIXED_HEADER);
    for v in volumes {
        put_str(&mut h, &v.name);
        put_str(&mut h, &v.path);
        put_str(&mut h, &v.file_system);
        h.extend_from_slice(&v.serial.to_le_bytes());
        h.extend_from_slice(&v.usn_journal_id.to_le_bytes());
        h.extend_from_slice(&v.checkpoint_usn.to_le_bytes());
        h.extend_from_slice(&v.mft_records.to_le_bytes());
        h.extend_from_slice(&v.last_scan.to_le_bytes());
    }
    for row in table {
        h.extend_from_slice(&row.id.to_le_bytes());
        h.extend_from_slice(&0u32.to_le_bytes());
        h.extend_from_slice(&row.offset.to_le_bytes());
        h.extend_from_slice(&row.length.to_le_bytes());
        h.extend_from_slice(&row.checksum.to_le_bytes());
    }
    let sum = XxHash3_64::oneshot(&h);
    h.extend_from_slice(&sum.to_le_bytes());
    h
}

/// Saves `store`, its `sort` data (skipped unless it belongs to this store
/// content) and the volume records to `path`, creating its folder. Writes
/// `<path>.tmp`, flushes it to disk, then renames the current file to the
/// backup ([`backup_path`]) and the new one into place, so a crash leaves
/// either the old or the new file, or at worst the backup. Returns the file
/// size.
///
/// # Errors
///
/// Any file system error; the temporary file is removed again.
pub fn save(
    path: &Path,
    store: &Store,
    sort: Option<&SortIndex>,
    volumes: &[VolumeRecord],
) -> io::Result<u64> {
    let mut sections: Vec<(u32, Payload<'_>)> = vec![
        (section::NAME_OFFSETS, Payload::U32(store.name_offsets())),
        (section::NAME_POOL, Payload::U8(store.name_pool())),
        (section::PARENTS, Payload::U32(store.parents())),
        (section::FLAGS, Payload::U16(store.flags_column())),
        (
            section::NAMES_OUT_OF_ORDER,
            Payload::U32(store.names_out_of_order()),
        ),
    ];
    let optional = [
        (section::SIZE, store.size_column()),
        (section::DATE_MODIFIED, store.date_modified_column()),
        (section::DATE_CREATED, store.date_created_column()),
        (section::DATE_ACCESSED, store.date_accessed_column()),
    ];
    for (id, col) in optional {
        if let Some(col) = col {
            sections.push((id, Payload::U64(col)));
        }
    }
    if let Some(col) = store.attributes_column() {
        sections.push((section::ATTRIBUTES, Payload::U32(col)));
    }
    if let Some(col) = store.mft_sequence_column() {
        sections.push((section::MFT_SEQUENCE, Payload::U16(col)));
    }
    if let Some(col) = store.mft_record_column() {
        sections.push((section::MFT_RECORD, Payload::U32(col)));
    }
    // Sort data with a delta is saved merged.
    let merged = sort
        .filter(|s| s.is_current(store) && s.delta_len() > 0)
        .map(|s| s.rebased(store));
    if let Some(sort) = merged
        .as_ref()
        .or_else(|| sort.filter(|s| s.is_current(store)))
    {
        let p = sort.parts();
        sections.push((section::SORT_NAME_ORDER, Payload::U32(p.name_order)));
        sections.push((section::SORT_NAME_RANK, Payload::U32(p.name_rank)));
        sections.push((section::SORT_PATH_ORDER, Payload::U32(p.path_order)));
        if let Some(o) = p.size_order {
            sections.push((section::SORT_SIZE_ORDER, Payload::U32(o)));
        }
        if let Some(o) = p.date_order {
            sections.push((section::SORT_DATE_ORDER, Payload::U32(o)));
        }
    }

    let saved = filetime(SystemTime::now());
    let mut table: Vec<TableRow> = sections
        .iter()
        .map(|(id, _)| TableRow {
            id: *id,
            offset: 0,
            length: 0,
            checksum: 0,
        })
        .collect();
    let header_len = header(store, volumes, &table, saved, 0).len();
    let mut offset = header_len as u64;
    for (row, (_, payload)) in table.iter_mut().zip(&sections) {
        row.offset = offset;
        row.length = payload.byte_len();
        offset += row.length;
    }

    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        fs::create_dir_all(dir)?;
    }
    let tmp = temp_path(path);
    let written = (|| {
        let mut w = BufWriter::with_capacity(1 << 20, File::create(&tmp)?);
        w.write_all(&vec![0u8; header_len])?;
        for (row, (_, payload)) in table.iter_mut().zip(&sections) {
            row.checksum = payload.write(&mut w)?;
        }
        let mut file = w.into_inner().map_err(io::IntoInnerError::into_error)?;
        file.seek(SeekFrom::Start(0))?;
        file.write_all(&header(store, volumes, &table, saved, header_len as u32))?;
        file.sync_all()
    })();
    if let Err(e) = written {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    if path.exists() {
        fs::rename(path, backup_path(path))?;
    }
    fs::rename(&tmp, path)?;
    Ok(offset)
}

// ----- reading ---------------------------------------------------------------

struct Cursor<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], SnapshotError> {
        let end = self
            .pos
            .checked_add(n)
            .filter(|&e| e <= self.buf.len())
            .ok_or(SnapshotError::Corrupt("header too short"))?;
        let s = &self.buf[self.pos..end];
        self.pos = end;
        Ok(s)
    }

    fn u16(&mut self) -> Result<u16, SnapshotError> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    fn u32(&mut self) -> Result<u32, SnapshotError> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn u64(&mut self) -> Result<u64, SnapshotError> {
        let b = self.take(8)?;
        let mut a = [0u8; 8];
        a.copy_from_slice(b);
        Ok(u64::from_le_bytes(a))
    }

    fn str(&mut self) -> Result<String, SnapshotError> {
        let n = self.u16()?;
        let b = self.take(usize::from(n))?;
        String::from_utf8(b.to_vec()).map_err(|_| SnapshotError::Corrupt("volume record text"))
    }
}

fn to_vec<const N: usize, T>(
    bytes: &[u8],
    from: impl Fn([u8; N]) -> T,
) -> Result<Vec<T>, SnapshotError> {
    let (values, rest) = bytes.as_chunks::<N>();
    if !rest.is_empty() {
        return Err(SnapshotError::Corrupt("section length"));
    }
    Ok(values.iter().map(|&a| from(a)).collect())
}

fn section_name(id: u32) -> &'static str {
    match id {
        section::NAME_OFFSETS => "name offsets",
        section::NAME_POOL => "name pool",
        section::PARENTS => "parents",
        section::FLAGS => "flags",
        section::NAMES_OUT_OF_ORDER => "renamed entries",
        section::MFT_SEQUENCE => "MFT sequence",
        section::MFT_RECORD => "MFT record",
        section::SIZE => "size",
        section::DATE_MODIFIED => "date modified",
        section::DATE_CREATED => "date created",
        section::DATE_ACCESSED => "date accessed",
        section::ATTRIBUTES => "attributes",
        section::SORT_NAME_ORDER
        | section::SORT_NAME_RANK
        | section::SORT_PATH_ORDER
        | section::SORT_SIZE_ORDER
        | section::SORT_DATE_ORDER => "sort data",
        _ => "a section",
    }
}

/// Loads the snapshot at `path` and checks it: magic, version, every
/// checksum, and that the columns fit together (see `Store::from_parts`).
///
/// # Errors
///
/// [`SnapshotError`]; a missing file is `Io` with `NotFound`.
pub fn load(path: &Path) -> Result<Snapshot, SnapshotError> {
    let mut file = File::open(path)?;
    let file_bytes = file.metadata()?.len();
    let mut fixed = [0u8; FIXED_HEADER];
    file.read_exact(&mut fixed).map_err(|e| {
        if e.kind() == io::ErrorKind::UnexpectedEof {
            SnapshotError::NotASnapshot
        } else {
            SnapshotError::Io(e)
        }
    })?;
    if fixed[..8] != MAGIC {
        return Err(SnapshotError::NotASnapshot);
    }
    let mut c = Cursor {
        buf: &fixed,
        pos: 8,
    };
    let version = c.u32()?;
    if version != FORMAT_VERSION {
        return Err(SnapshotError::Version(version));
    }
    let _flags = c.u32()?;
    let header_len = u64::from(c.u32()?);
    if header_len < (FIXED_HEADER + 8) as u64 || header_len > MAX_HEADER.min(file_bytes) {
        return Err(SnapshotError::Corrupt("header length"));
    }
    let mut header = fixed.to_vec();
    header.resize(header_len as usize, 0);
    file.read_exact(&mut header[FIXED_HEADER..])?;
    let (body, sum) = header.split_at(header.len() - 8);
    if XxHash3_64::oneshot(body) != u64::from_le_bytes(sum.try_into().unwrap_or_default()) {
        return Err(SnapshotError::Checksum("the header"));
    }

    let mut c = Cursor { buf: body, pos: 20 };
    let section_count = c.u32()? as usize;
    let volume_count = c.u32()? as usize;
    let config =
        config_from_bits(c.u32()?).ok_or(SnapshotError::Corrupt("unknown column settings"))?;
    let entries = c.u64()?;
    let ordered_name_end = c.u64()?;
    let dead_name_bytes = c.u64()?;
    let saved = c.u64()?;
    let writer = c.take(WRITER_BYTES)?;
    let writer = String::from_utf8_lossy(writer)
        .trim_end_matches('\0')
        .to_string();
    let mut volumes = Vec::with_capacity(volume_count.min(64));
    for _ in 0..volume_count {
        volumes.push(VolumeRecord {
            name: c.str()?,
            path: c.str()?,
            file_system: c.str()?,
            serial: c.u32()?,
            usn_journal_id: c.u64()?,
            checkpoint_usn: c.u64()? as i64,
            mft_records: c.u64()?,
            last_scan: c.u64()?,
        });
    }
    if section_count > (body.len() - c.pos) / TABLE_ROW {
        return Err(SnapshotError::Corrupt("section table"));
    }
    let mut table = Vec::with_capacity(section_count);
    for _ in 0..section_count {
        let id = c.u32()?;
        let _reserved = c.u32()?;
        let row = TableRow {
            id,
            offset: c.u64()?,
            length: c.u64()?,
            checksum: c.u64()?,
        };
        let end = row.offset.checked_add(row.length);
        if row.offset < header_len || end.is_none_or(|e| e > file_bytes) {
            return Err(SnapshotError::Corrupt("section outside the file"));
        }
        table.push(row);
    }
    if c.pos != body.len() {
        return Err(SnapshotError::Corrupt("header length"));
    }

    // Sections in file order: sequential reads.
    table.sort_by_key(|r| r.offset);
    let mut parts = StoreParts {
        config,
        ordered_name_end: usize::try_from(ordered_name_end)
            .map_err(|_| SnapshotError::Corrupt("name pool bookkeeping"))?,
        dead_name_bytes: usize::try_from(dead_name_bytes)
            .map_err(|_| SnapshotError::Corrupt("name pool bookkeeping"))?,
        ..StoreParts::default()
    };
    let mut sort: [Option<Vec<u32>>; 5] = Default::default();
    let mut seen: Vec<u32> = Vec::new();
    let mut buf: Vec<u8> = Vec::new();
    for row in &table {
        if seen.contains(&row.id) {
            return Err(SnapshotError::Corrupt("a section appears twice"));
        }
        seen.push(row.id);
        let len =
            usize::try_from(row.length).map_err(|_| SnapshotError::Corrupt("section length"))?;
        file.seek(SeekFrom::Start(row.offset))?;
        // The name pool is read straight into its own vector; the others go
        // through one reused buffer and are converted.
        let mut pool = Vec::new();
        let target = if row.id == section::NAME_POOL {
            &mut pool
        } else {
            &mut buf
        };
        target.clear();
        target.resize(len, 0);
        file.read_exact(target)?;
        if XxHash3_64::oneshot(target) != row.checksum {
            return Err(SnapshotError::Checksum(section_name(row.id)));
        }
        let bytes = &buf[..];
        let u32s = || to_vec(bytes, u32::from_le_bytes);
        let u64s = || to_vec(bytes, u64::from_le_bytes);
        match row.id {
            section::NAME_OFFSETS => parts.name_offsets = u32s()?,
            section::NAME_POOL => parts.name_pool = pool,
            section::PARENTS => parts.parents = u32s()?,
            section::FLAGS => parts.flags = to_vec(bytes, u16::from_le_bytes)?,
            section::NAMES_OUT_OF_ORDER => parts.names_out_of_order = u32s()?,
            section::MFT_SEQUENCE => {
                parts.mft_sequence = Some(to_vec(bytes, u16::from_le_bytes)?);
            }
            section::MFT_RECORD => parts.mft_record = Some(u32s()?),
            section::SIZE => parts.size = Some(u64s()?),
            section::DATE_MODIFIED => parts.date_modified = Some(u64s()?),
            section::DATE_CREATED => parts.date_created = Some(u64s()?),
            section::DATE_ACCESSED => parts.date_accessed = Some(u64s()?),
            section::ATTRIBUTES => parts.attributes = Some(u32s()?),
            section::SORT_NAME_ORDER => sort[0] = Some(u32s()?),
            section::SORT_NAME_RANK => sort[1] = Some(u32s()?),
            section::SORT_PATH_ORDER => sort[2] = Some(u32s()?),
            section::SORT_SIZE_ORDER => sort[3] = Some(u32s()?),
            section::SORT_DATE_ORDER => sort[4] = Some(u32s()?),
            _ => {}
        }
    }
    let required = [
        section::NAME_OFFSETS,
        section::NAME_POOL,
        section::PARENTS,
        section::FLAGS,
        section::NAMES_OUT_OF_ORDER,
    ];
    if !required.iter().all(|id| seen.contains(id)) {
        return Err(SnapshotError::Corrupt("a column is missing"));
    }
    if parts.flags.len() as u64 != entries {
        return Err(SnapshotError::Corrupt("entry count"));
    }
    let store = Store::from_parts(parts).map_err(SnapshotError::Corrupt)?;
    let sort = match sort {
        [
            Some(name_order),
            Some(name_rank),
            Some(path_order),
            size_order,
            date_order,
        ] => Some(
            SortIndex::from_parts(
                &store,
                SortParts {
                    name_order,
                    name_rank,
                    path_order,
                    size_order,
                    date_order,
                },
            )
            .ok_or(SnapshotError::Corrupt("sort data does not fit the entries"))?,
        ),
        [None, None, None, None, None] => None,
        _ => return Err(SnapshotError::Corrupt("sort data incomplete")),
    };
    Ok(Snapshot {
        store,
        sort,
        volumes,
        saved,
        writer,
        file_bytes,
    })
}

/// Loads `path`, or its backup when `path` cannot be loaded. The flag is true
/// when the backup was used. The error is the one for `path`.
///
/// # Errors
///
/// When neither loads.
pub fn load_or_backup(path: &Path) -> Result<(Snapshot, bool), SnapshotError> {
    match load(path) {
        Ok(s) => Ok((s, false)),
        Err(e) => load(&backup_path(path)).map(|s| (s, true)).map_err(|_| e),
    }
}

#[cfg(test)]
mod tests;
