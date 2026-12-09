//! Building the index from a volume's MFT.
//!
//! [`MftVolume::open`] reads the boot sector and `$MFT`'s own record (record
//! 0) to learn where the MFT lies: its data runs, gathered from every extent
//! when `$MFT` has an attribute list. [`MftVolume::scan`] then reads the MFT
//! along those runs in large sequential chunks on one thread, parses each
//! chunk's records in parallel (rayon), and adds the entries to a
//! [`StoreBuilder`] on the calling thread while the next chunk is read.
//!
//! What becomes an entry:
//!
//! - Record 5 (the root folder) is the volume root, named like the crawler's
//!   (`C:`). The other system records 0 to 15 (`$MFT`, `$Bitmap`, `$Extend`,
//!   ...) and everything below `$Extend` are left out, as Windows hides them
//!   from directory listings (and Everything from its index).
//! - Every other record in use with a name. Its key is the record number, its
//!   parent key the parent folder's record number.
//! - A file with hard links gets one entry per name (DOS 8.3 names are not
//!   names of their own). The first name, in attribute order, is the primary
//!   entry; the others are flagged
//!   [`HARD_LINK_SECONDARY`](crate::index::store::flags::HARD_LINK_SECONDARY)
//!   and keyed `record | link << 48`. Folders cannot have hard links.
//! - Metadata: dates and attributes from `$STANDARD_INFORMATION` (what
//!   Explorer and `FindFirstFileExW` show), the directory bit added for
//!   folders; the size of the unnamed `$DATA` stream.
//! - Records whose attributes spill into extension records (attribute list)
//!   are completed from those records before they are added, whatever order
//!   the records come in.

use super::boot::{BOOT_READ_BYTES, BootSector};
use super::entries::{
    FIRST_USER_RECORD, LinkName, NtfsBuilder, RecordState, VolumeMap, is_system_record,
};
use super::record::{
    ATTRIBUTE_DIRECTORY, AttributeList, DataExtent, FileRecord, ParseOptions, attr,
    parse_attribute_list,
};
use super::runs::{DataRun, total_clusters};
use super::{FileReference, ParseError};
use crate::index::store::BuildReport;
use crate::index::store::{ColumnConfig, Meta, NameBuf, Store, UNKNOWN_U64};
use rayon::prelude::*;
use std::collections::HashMap;
use std::fmt;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// Where [`MftVolume::read_state_from`] gets single MFT records.
pub trait RecordSource {
    /// The bytes of a record, `None` when it is not in use (sources that
    /// cannot tell return the bytes and the parser decides).
    ///
    /// # Errors
    ///
    /// When reading fails.
    fn fetch(&self, record: u64) -> Result<Option<Vec<u8>>, ScanError>;

    /// True when the bytes may come with the fixups already applied (records
    /// from memory rather than the disk).
    fn fixups_may_be_applied(&self) -> bool {
        false
    }
}

impl<R: ReadAt + Sync> RecordSource for MftVolume<R> {
    fn fetch(&self, record: u64) -> Result<Option<Vec<u8>>, ScanError> {
        self.read_record(record).map(Some)
    }
}

/// Reads bytes at an absolute offset. Implemented for files (a volume
/// handle on Windows, an image file anywhere) and for byte slices (tests).
pub trait ReadAt {
    /// Fills `buf` from `offset` on.
    ///
    /// # Errors
    ///
    /// Any I/O error; reading past the end is `UnexpectedEof`.
    fn read_exact_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<()>;
}

impl ReadAt for [u8] {
    fn read_exact_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        let src = usize::try_from(offset)
            .ok()
            .and_then(|o| self.get(o..o.checked_add(buf.len())?))
            .ok_or_else(|| io::Error::from(io::ErrorKind::UnexpectedEof))?;
        buf.copy_from_slice(src);
        Ok(())
    }
}

impl ReadAt for Vec<u8> {
    fn read_exact_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        self.as_slice().read_exact_at(offset, buf)
    }
}

impl<T: ReadAt + ?Sized> ReadAt for &T {
    fn read_exact_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        (**self).read_exact_at(offset, buf)
    }
}

#[cfg(windows)]
impl ReadAt for std::fs::File {
    fn read_exact_at(&self, mut offset: u64, mut buf: &mut [u8]) -> io::Result<()> {
        use std::os::windows::fs::FileExt as _;
        while !buf.is_empty() {
            match self.seek_read(buf, offset) {
                Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
                Ok(n) => {
                    buf = &mut buf[n..];
                    offset += n as u64;
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }
}

#[cfg(unix)]
impl ReadAt for std::fs::File {
    fn read_exact_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        std::os::unix::fs::FileExt::read_exact_at(self, buf, offset)
    }
}

/// Why a volume could not be read.
#[derive(Debug)]
pub enum ScanError {
    /// Reading the volume failed.
    Io(io::Error),
    /// The boot sector or `$MFT`'s own record is not usable.
    Parse(ParseError),
    /// The scan was cancelled.
    Cancelled,
}

impl fmt::Display for ScanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "reading the volume failed: {e}"),
            Self::Parse(e) => write!(f, "the volume's MFT cannot be read: {e}"),
            Self::Cancelled => f.write_str("cancelled"),
        }
    }
}

impl std::error::Error for ScanError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(e) => Some(e),
            Self::Parse(e) => Some(e),
            Self::Cancelled => None,
        }
    }
}

impl From<io::Error> for ScanError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

impl From<ParseError> for ScanError {
    fn from(e: ParseError) -> Self {
        Self::Parse(e)
    }
}

/// How to scan.
#[derive(Clone, Debug)]
pub struct ScanOptions {
    /// The root entry's name, for example `C:`.
    pub root_name: String,
    /// Optional columns of the store.
    pub columns: ColumnConfig,
    /// Bytes per sequential read (rounded to whole clusters and records).
    pub chunk_bytes: usize,
}

impl ScanOptions {
    /// Default options for a drive: root named `X:`.
    pub fn drive(letter: char) -> Self {
        Self {
            root_name: format!("{}:", letter.to_ascii_uppercase()),
            columns: ColumnConfig::DEFAULT,
            chunk_bytes: 8 << 20,
        }
    }
}

/// Counters a scan updates while it runs.
#[derive(Debug, Default)]
pub struct ScanProgress {
    records: AtomicU64,
    bytes: AtomicU64,
}

impl ScanProgress {
    /// MFT records read so far.
    pub fn records(&self) -> u64 {
        self.records.load(Ordering::Relaxed)
    }

    /// Bytes read from the volume so far.
    pub fn bytes(&self) -> u64 {
        self.bytes.load(Ordering::Relaxed)
    }
}

/// What a scan found besides the store.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScanReport {
    /// MFT records read (the MFT's initialised size over the record size).
    pub records: u64,
    /// Records in use (base and extension records).
    pub in_use: u64,
    /// Extension records (attributes of another record).
    pub extension_records: u64,
    /// Records that could not be parsed (torn, `BAAD`, corrupt fields) while
    /// marked as FILE records. Unused records do not count.
    pub bad_records: u64,
    /// Further hard-link names added as entries of their own.
    pub hard_link_names: u64,
    /// System files and the `$Extend` tree left out on purpose.
    pub system_skipped: u64,
    /// In-use records without a name (nothing to list).
    pub nameless: u64,
    /// Extension records whose base record is missing or was reused.
    pub stray_extensions: u64,
    /// Entries whose parent folder is missing (not counting the `$Extend`
    /// tree); they and everything below them are left out.
    pub orphans: Vec<u64>,
    /// What the store builder reported.
    pub build: BuildReport,
    /// Bytes read from the volume.
    pub bytes_read: u64,
    /// Time spent waiting for reads (on the reading thread).
    pub read_time: Duration,
}

/// What [`MftVolume::scan_records`] counted.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecordScanReport {
    /// MFT records read.
    pub records: u64,
    /// Records in use (base and extension records).
    pub in_use: u64,
    /// Extension records.
    pub extension_records: u64,
    /// Unreadable records marked as FILE records.
    pub bad_records: u64,
    /// System records (0 to 15 except the root) left out.
    pub system_records: u64,
    /// Extension records whose base record is missing or was reused.
    pub stray_extensions: u64,
    /// Bytes read from the volume.
    pub bytes_read: u64,
    /// Time spent waiting for reads.
    pub read_time: Duration,
}

/// A finished scan.
#[derive(Debug)]
pub struct NtfsScan {
    /// The index.
    pub store: Store,
    /// Record numbers to entries, for applying changes later.
    pub map: VolumeMap,
    /// Counts.
    pub report: ScanReport,
    /// Time from the start of the scan to the built store.
    pub elapsed: Duration,
}

/// An NTFS volume opened for reading its MFT.
#[derive(Debug)]
pub struct MftVolume<R> {
    reader: R,
    boot: BootSector,
    mft_runs: Vec<DataRun>,
    records: u64,
}

impl<R: ReadAt + Sync> MftVolume<R> {
    /// Reads the boot sector and `$MFT`'s record and finds the MFT's runs.
    ///
    /// # Errors
    ///
    /// [`ScanError::Io`] when reading fails (for a volume handle, typically
    /// access denied without administrator rights), [`ScanError::Parse`]
    /// when the volume is not NTFS or `$MFT`'s record does not make sense.
    pub fn open(reader: R) -> Result<Self, ScanError> {
        let mut first = vec![0u8; BOOT_READ_BYTES];
        reader.read_exact_at(0, &mut first)?;
        let boot = BootSector::parse(&first)?;
        let mut volume = Self {
            reader,
            boot,
            mft_runs: Vec::new(),
            records: 0,
        };
        volume.find_mft()?;
        Ok(volume)
    }

    /// The boot sector.
    pub fn boot(&self) -> &BootSector {
        &self.boot
    }

    /// The MFT's data runs, in virtual cluster order.
    pub fn mft_runs(&self) -> &[DataRun] {
        &self.mft_runs
    }

    /// Number of MFT records (in use or not).
    pub fn record_count(&self) -> u64 {
        self.records
    }

    /// The raw bytes of one MFT record (fixups not applied).
    ///
    /// # Errors
    ///
    /// When the record is past the MFT's end or reading fails.
    pub fn read_record(&self, record: u64) -> Result<Vec<u8>, ScanError> {
        if record >= self.records {
            return Err(ParseError::Corrupt("record number past the MFT").into());
        }
        let rs = u64::from(self.boot.record_size);
        self.read_along(&self.mft_runs, record * rs, rs as usize)
    }

    /// Reads `len` bytes at `offset` of the data described by `runs`, in whole
    /// clusters (a volume handle only accepts sector-aligned reads).
    fn read_along(&self, runs: &[DataRun], offset: u64, len: usize) -> Result<Vec<u8>, ScanError> {
        let bad = ParseError::Corrupt("read outside the data runs");
        let cs = self.boot.cluster_size;
        let end = offset.checked_add(len as u64).ok_or(bad)?;
        let first_vcn = offset / cs;
        let end_vcn = end.div_ceil(cs);
        let span = usize::try_from((end_vcn - first_vcn) * cs).map_err(|_| bad)?;
        let mut buf = vec![0u8; span];
        let mut vcn = 0u64;
        let mut covered = first_vcn;
        for run in runs {
            let run_end = vcn.saturating_add(run.clusters);
            let from = covered.max(vcn);
            let to = end_vcn.min(run_end);
            if from < to && from == covered {
                let at = ((from - first_vcn) * cs) as usize;
                let n = ((to - from) * cs) as usize;
                if let Some(lcn) = run.lcn {
                    let pos = (lcn + (from - vcn)).checked_mul(cs).ok_or(bad)?;
                    self.reader.read_exact_at(pos, &mut buf[at..at + n])?;
                }
                covered = to;
            }
            vcn = run_end;
            if covered >= end_vcn {
                break;
            }
        }
        if covered < end_vcn {
            return Err(bad.into());
        }
        let skip = (offset - first_vcn * cs) as usize;
        buf.drain(..skip);
        buf.truncate(len);
        Ok(buf)
    }

    /// Gathers `$MFT`'s runs from record 0 and, if `$MFT` has an attribute
    /// list, from the extension records holding its other `$DATA` extents.
    fn find_mft(&mut self) -> Result<(), ScanError> {
        let bad = ParseError::Corrupt;
        let rs = u64::from(self.boot.record_size);
        let cs = self.boot.cluster_size;
        let start = vec![DataRun {
            lcn: Some(self.boot.mft_lcn),
            clusters: rs.div_ceil(cs),
        }];
        let mut raw = self.read_along(&start, 0, rs as usize)?;
        let options = ParseOptions {
            data_runs: true,
            ..ParseOptions::default()
        };
        let rec0 = FileRecord::parse(&mut raw, options)?;
        if !rec0.in_use() || rec0.base.is_some() {
            return Err(bad("$MFT record").into());
        }
        let data = rec0.data.ok_or(bad("$MFT has no data attribute"))?;
        if data.resident {
            return Err(bad("$MFT data is resident").into());
        }
        let mut extents: Vec<DataExtent> = rec0.data_extents;
        if !extents.iter().any(|e| e.lowest_vcn == 0) {
            return Err(bad("$MFT's first extent").into());
        }

        if let Some(list) = rec0.attribute_list {
            let entries = match list {
                AttributeList::Resident(e) => e,
                AttributeList::NonResident { runs, size } => {
                    let size = usize::try_from(size)
                        .ok()
                        .filter(|&s| s <= 1 << 24)
                        .ok_or(bad("$MFT attribute list size"))?;
                    parse_attribute_list(&self.read_along(&runs, 0, size)?)?
                }
            };
            let mut wanted: Vec<_> = entries
                .into_iter()
                .filter(|e| e.attr_type == attr::DATA && e.name.is_empty() && e.record.record != 0)
                .collect();
            wanted.sort_by_key(|e| e.lowest_vcn);
            for entry in wanted {
                if extents.iter().any(|e| e.lowest_vcn == entry.lowest_vcn) {
                    continue;
                }
                // The extension record lies in an extent found so far.
                let runs = merge_extents(&extents, false)?;
                let offset = entry
                    .record
                    .record
                    .checked_mul(rs)
                    .ok_or(bad("$MFT attribute list"))?;
                let mut raw = self.read_along(&runs, offset, rs as usize)?;
                let ext = FileRecord::parse(&mut raw, options)?;
                if ext.base.map(|b| b.record) != Some(0) || ext.sequence != entry.record.sequence {
                    return Err(bad("$MFT extension record").into());
                }
                extents.extend(
                    ext.data_extents
                        .into_iter()
                        .filter(|e| e.lowest_vcn == entry.lowest_vcn),
                );
            }
        }
        let runs = merge_extents(&extents, true)?;
        // Every run must lie on the volume; the MFT is never sparse. This
        // also bounds the record count by the volume size.
        let volume_clusters = self.boot.volume_bytes() / cs;
        for r in &runs {
            let inside = r
                .lcn
                .and_then(|l| l.checked_add(r.clusters))
                .is_some_and(|end| end <= volume_clusters);
            if !inside {
                return Err(bad("$MFT run outside the volume").into());
            }
        }
        let bytes = data.size.min(data.initialized);
        let records = bytes / rs;
        if total_clusters(&runs).saturating_mul(cs) < records * rs {
            return Err(bad("$MFT runs shorter than its size").into());
        }
        self.mft_runs = runs;
        self.records = records;
        Ok(())
    }

    /// Reads and parses the whole MFT and builds the index.
    ///
    /// # Errors
    ///
    /// [`ScanError::Io`] when a read fails, [`ScanError::Cancelled`] when
    /// `cancel` is set. Single bad records are counted, not errors.
    pub fn scan(
        &self,
        options: &ScanOptions,
        progress: &ScanProgress,
        cancel: &AtomicBool,
    ) -> Result<NtfsScan, ScanError> {
        let start = Instant::now();
        let capacity = usize::try_from(self.records).unwrap_or(0).min(1 << 26);
        let mut builder = NtfsBuilder::new(options.columns, capacity);
        let volume = builder.add_volume(&options.root_name);
        let records = self.scan_records(options.chunk_bytes, progress, cancel, &mut |s| {
            builder.add(volume, &s)
        })?;
        let built = builder.finish();
        let report = ScanReport {
            records: records.records,
            in_use: records.in_use,
            extension_records: records.extension_records,
            bad_records: records.bad_records,
            hard_link_names: built.hard_link_names,
            system_skipped: records.system_records + built.below_system,
            nameless: built.nameless,
            stray_extensions: records.stray_extensions,
            orphans: built.orphans,
            build: built.report,
            bytes_read: records.bytes_read,
            read_time: records.read_time,
        };
        Ok(NtfsScan {
            store: built.store,
            map: built.maps.into_iter().next().unwrap_or_default(),
            report,
            elapsed: start.elapsed(),
        })
    }

    /// Reads and parses the whole MFT and hands every file and folder to
    /// `on_state` (base records merged with their extension records; system
    /// records other than the root are left out). This is what the service
    /// streams to the app; [`MftVolume::scan`] builds a store from it.
    ///
    /// # Errors
    ///
    /// As for [`MftVolume::scan`].
    pub fn scan_records(
        &self,
        chunk_bytes: usize,
        progress: &ScanProgress,
        cancel: &AtomicBool,
        on_state: &mut dyn FnMut(RecordState),
    ) -> Result<RecordScanReport, ScanError> {
        let rs = self.boot.record_size as usize;
        let cs = self.boot.cluster_size as usize;
        let unit = rs.max(cs);
        let chunk = chunk_bytes.max(unit).next_multiple_of(unit);
        let total = self.records * rs as u64;

        let (tx, rx) = mpsc::sync_channel::<io::Result<(u64, Vec<u8>)>>(2);
        let mut collector = Merger::new(self.records, on_state);
        let mut read_time = Duration::ZERO;
        std::thread::scope(|s| -> Result<(), ScanError> {
            let reader = s.spawn(|| {
                let t = self.read_chunks(total, chunk, progress, cancel, &tx);
                drop(tx);
                t
            });
            let mut result = Ok(());
            for msg in &rx {
                match msg {
                    Ok((first_record, mut bytes)) => {
                        let parsed: Vec<Parsed> = bytes
                            .par_chunks_mut(rs)
                            .enumerate()
                            .map(|(i, rec)| parse_one(first_record + i as u64, rec))
                            .collect();
                        progress
                            .records
                            .fetch_add(parsed.len() as u64, Ordering::Relaxed);
                        for p in parsed {
                            collector.take(p);
                        }
                    }
                    Err(e) => {
                        result = Err(ScanError::Io(e));
                        break;
                    }
                }
                if cancel.load(Ordering::Relaxed) {
                    result = Err(ScanError::Cancelled);
                    break;
                }
            }
            drop(rx);
            read_time = reader.join().unwrap_or_default();
            result
        })?;
        if cancel.load(Ordering::Relaxed) {
            return Err(ScanError::Cancelled);
        }
        let mut report = collector.finish();
        report.bytes_read = progress.bytes();
        report.read_time = read_time;
        Ok(report)
    }

    /// The current state of one record, read and parsed on its own (with its
    /// extension records): what the service sends when the USN journal
    /// reports a change. `None` when the record is not a listed file or
    /// folder now (unused, an extension record, a system record).
    ///
    /// # Errors
    ///
    /// When reading fails or the record is torn or corrupt.
    pub fn read_state(&self, record: u64) -> Result<Option<RecordState>, ScanError> {
        self.read_state_from(record, self)
    }

    /// Like [`MftVolume::read_state`], with the records (base and extension)
    /// taken from `source`; only a non-resident attribute list is read from
    /// this volume. On Windows the service reads records through
    /// `FSCTL_GET_NTFS_FILE_RECORD`, which sees changes not yet written to
    /// the disk.
    ///
    /// # Errors
    ///
    /// As for [`MftVolume::read_state`].
    pub fn read_state_from(
        &self,
        record: u64,
        source: &dyn RecordSource,
    ) -> Result<Option<RecordState>, ScanError> {
        let options = ParseOptions {
            fixups_may_be_applied: source.fixups_may_be_applied(),
            ..ParseOptions::default()
        };
        let Some(mut raw) = source.fetch(record)? else {
            return Ok(None);
        };
        let base = match FileRecord::parse(&mut raw, options) {
            Ok(r) => r,
            Err(ParseError::NotAFileRecord) => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        let Some(mut state) = base_state(record, &base) else {
            return Ok(None);
        };
        if let Some(list) = &base.attribute_list {
            let entries = match list {
                AttributeList::Resident(e) => e.clone(),
                AttributeList::NonResident { runs, size } => {
                    let size = usize::try_from(*size)
                        .ok()
                        .filter(|&s| s <= 1 << 24)
                        .ok_or(ParseError::Corrupt("attribute list size"))?;
                    parse_attribute_list(&self.read_along(runs, 0, size)?)?
                }
            };
            let mut others: Vec<FileReference> = entries
                .iter()
                .map(|e| e.record)
                .filter(|r| r.record != record)
                .collect();
            others.sort_unstable();
            others.dedup();
            for other in others {
                let Some(mut raw) = source.fetch(other.record)? else {
                    continue;
                };
                let ext = FileRecord::parse(&mut raw, options)?;
                let base_ref = FileReference {
                    record,
                    sequence: state.state.sequence,
                };
                if ext.in_use() && ext.base == Some(base_ref) {
                    state.absorb(&ext);
                }
            }
        }
        Ok(Some(state.finish()))
    }

    /// The reading thread: sends chunks of whole records in MFT order.
    /// Returns the time spent in reads.
    fn read_chunks(
        &self,
        total: u64,
        chunk: usize,
        progress: &ScanProgress,
        cancel: &AtomicBool,
        tx: &mpsc::SyncSender<io::Result<(u64, Vec<u8>)>>,
    ) -> Duration {
        let rs = self.boot.record_size as u64;
        let cs = self.boot.cluster_size;
        let mut waited = Duration::ZERO;
        let mut buf: Vec<u8> = Vec::with_capacity(chunk);
        let mut buf_start = 0u64; // MFT byte offset of buf[0]
        let mut done = 0u64; // MFT bytes read
        for run in &self.mft_runs {
            let run_bytes = run.clusters * cs;
            let mut in_run = 0u64;
            while in_run < run_bytes && done < total {
                if cancel.load(Ordering::Relaxed) {
                    return waited;
                }
                let room = (chunk - buf.len()) as u64;
                let n = room
                    .min(run_bytes - in_run)
                    .min((total - done).next_multiple_of(cs));
                let at = buf.len();
                buf.resize(at + n as usize, 0);
                if let Some(lcn) = run.lcn {
                    let t = Instant::now();
                    let r = self.reader.read_exact_at(lcn * cs + in_run, &mut buf[at..]);
                    waited += t.elapsed();
                    if let Err(e) = r {
                        let _ = tx.send(Err(e));
                        return waited;
                    }
                    progress.bytes.fetch_add(n, Ordering::Relaxed);
                }
                in_run += n;
                done += n;
                if buf.len() == chunk {
                    let next = std::mem::replace(&mut buf, Vec::with_capacity(chunk));
                    if tx.send(Ok((buf_start / rs, next))).is_err() {
                        return waited;
                    }
                    buf_start += chunk as u64;
                }
            }
        }
        // Whole records only: the runs can reach past the MFT's size.
        let keep = (total - buf_start).min(buf.len() as u64);
        buf.truncate((keep - keep % rs) as usize);
        if !buf.is_empty() {
            let _ = tx.send(Ok((buf_start / rs, buf)));
        }
        waited
    }
}

/// Concatenates `$DATA` extents in VCN order. With `complete`, the extents
/// must cover VCN 0 on without gaps; without it, the run of extents from VCN
/// 0 that do so is used.
fn merge_extents(extents: &[DataExtent], complete: bool) -> Result<Vec<DataRun>, ParseError> {
    let bad = ParseError::Corrupt("$MFT extents");
    let mut sorted: Vec<&DataExtent> = extents.iter().collect();
    sorted.sort_by_key(|e| e.lowest_vcn);
    let mut runs = Vec::new();
    let mut next_vcn = 0u64;
    for e in sorted {
        if e.lowest_vcn != next_vcn {
            if complete {
                return Err(bad);
            }
            break;
        }
        let clusters = total_clusters(&e.runs);
        if e.highest_vcn.checked_add(1) != e.lowest_vcn.checked_add(clusters) {
            return Err(bad);
        }
        runs.extend_from_slice(&e.runs);
        next_vcn = e.lowest_vcn.checked_add(clusters).ok_or(bad)?;
    }
    if runs.is_empty() {
        return Err(bad);
    }
    Ok(runs)
}

// ----- per-record work (parallel) ---------------------------------------------

/// What one record contributes.
enum Parsed {
    /// Not in use or not a FILE record.
    Unused,
    /// Marked as a FILE record but unreadable.
    Bad,
    /// A system record (0 to 15) other than the root.
    System,
    /// A base record.
    Base(Box<PartialState>),
    /// An extension record holding attributes of another record.
    Extension(Box<ExtensionPart>),
}

/// A base record's state, before its extension records are merged in.
struct PartialState {
    state: RecordState,
    /// From the unnamed `$DATA`'s first extent, once found.
    size: Option<u64>,
    /// The record has an attribute list: wait for its extension records.
    extended: bool,
}

impl PartialState {
    fn absorb(&mut self, ext: &FileRecord) {
        self.add(names_of(ext), ext.data.map(|d| d.size));
    }

    fn add(&mut self, names: Vec<LinkName>, size: Option<u64>) {
        self.state.names.extend(names);
        if self.size.is_none() {
            self.size = size;
        }
    }

    fn finish(mut self) -> RecordState {
        dedupe_names(&mut self.state.names);
        self.state.meta.size = if self.state.folder {
            0
        } else {
            self.size.unwrap_or(0)
        };
        self.state
    }
}

struct ExtensionPart {
    base: FileReference,
    names: Vec<LinkName>,
    size: Option<u64>,
}

fn names_of(rec: &FileRecord) -> Vec<LinkName> {
    rec.listed_names()
        .filter_map(|n| {
            Some(LinkName {
                parent: n.parent,
                name: NameBuf::from_utf16(&n.name).ok()?,
            })
        })
        .collect()
}

/// The state of an in-use base record that is not a system record.
fn base_state(number: u64, rec: &FileRecord) -> Option<PartialState> {
    if !rec.in_use() || rec.base.is_some() || is_system_record(number) {
        return None;
    }
    let folder = rec.is_directory();
    let meta = match rec.standard {
        Some(si) => Meta {
            size: UNKNOWN_U64,
            date_modified: si.modified,
            date_created: si.created,
            date_accessed: si.accessed,
            attributes: (si.attributes & !0x3000_0000)
                | if folder { ATTRIBUTE_DIRECTORY } else { 0 },
        },
        None => Meta::UNKNOWN,
    };
    Some(PartialState {
        state: RecordState {
            record: number,
            sequence: rec.sequence,
            folder,
            meta,
            names: names_of(rec),
        },
        size: rec.data.map(|d| d.size),
        extended: rec.attribute_list.is_some(),
    })
}

fn parse_one(number: u64, buf: &mut [u8]) -> Parsed {
    let rec = match FileRecord::parse(buf, ParseOptions::default()) {
        Ok(r) => r,
        Err(ParseError::NotAFileRecord) => return Parsed::Unused,
        Err(_) => return Parsed::Bad,
    };
    if !rec.in_use() {
        return Parsed::Unused;
    }
    // The header's own number, when present, must match the position.
    if rec.record_number.is_some_and(|n| n != number & 0xFFFF_FFFF) {
        return Parsed::Bad;
    }
    if let Some(base) = rec.base {
        return Parsed::Extension(Box::new(ExtensionPart {
            base,
            names: names_of(&rec),
            size: rec.data.map(|d| d.size),
        }));
    }
    if is_system_record(number) {
        return Parsed::System;
    }
    base_state(number, &rec).map_or(Parsed::Unused, |s| Parsed::Base(Box::new(s)))
}

// ----- merging (calling thread) ---------------------------------------------------

/// Hands out record states, holding back those whose attributes spill into
/// extension records until the scan ends.
struct Merger<'a> {
    on_state: &'a mut dyn FnMut(RecordState),
    report: RecordScanReport,
    /// Base records waiting for their extension records.
    waiting: HashMap<u64, PartialState>,
    /// Extension records by base record number.
    extensions: HashMap<u64, Vec<ExtensionPart>>,
}

impl<'a> Merger<'a> {
    fn new(records: u64, on_state: &'a mut dyn FnMut(RecordState)) -> Self {
        Self {
            on_state,
            report: RecordScanReport {
                records,
                ..RecordScanReport::default()
            },
            waiting: HashMap::new(),
            extensions: HashMap::new(),
        }
    }

    fn take(&mut self, p: Parsed) {
        match p {
            Parsed::Unused => {}
            Parsed::Bad => self.report.bad_records += 1,
            Parsed::System => {
                self.report.in_use += 1;
                self.report.system_records += 1;
            }
            Parsed::Extension(e) => {
                self.report.in_use += 1;
                self.report.extension_records += 1;
                self.extensions.entry(e.base.record).or_default().push(*e);
            }
            Parsed::Base(b) => {
                self.report.in_use += 1;
                if b.extended {
                    self.waiting.insert(b.state.record, *b);
                } else {
                    (self.on_state)(b.finish());
                }
            }
        }
    }

    fn finish(mut self) -> RecordScanReport {
        let mut waiting: Vec<PartialState> = self.waiting.drain().map(|(_, b)| b).collect();
        waiting.sort_unstable_by_key(|b| b.state.record);
        for mut b in waiting {
            for e in self.extensions.remove(&b.state.record).unwrap_or_default() {
                if e.base.sequence == b.state.sequence {
                    b.add(e.names, e.size);
                } else {
                    self.report.stray_extensions += 1;
                }
            }
            (self.on_state)(b.finish());
        }
        // Extensions of records without an attribute list are of no use;
        // those of system records are expected.
        self.report.stray_extensions += self
            .extensions
            .iter()
            .filter(|&(&base, _)| base >= FIRST_USER_RECORD)
            .map(|(_, v)| v.len() as u64)
            .sum::<u64>();
        self.report
    }
}

/// Drops repeated (parent, name) pairs, keeping the first.
fn dedupe_names(names: &mut Vec<LinkName>) {
    let mut i = 0;
    while i < names.len() {
        if names[..i].contains(&names[i]) {
            names.remove(i);
        } else {
            i += 1;
        }
    }
}

/// Opening a drive's volume directly (Windows; needs administrator rights).
#[cfg(windows)]
#[derive(Debug)]
pub struct DirectNtfs;

#[cfg(windows)]
impl DirectNtfs {
    /// Opens `\\.\X:` for reading and its MFT.
    ///
    /// # Errors
    ///
    /// `Io` with `PermissionDenied` without administrator rights; `Parse`
    /// with [`ParseError::NotNtfs`] for other file systems.
    pub fn open_drive(letter: char) -> Result<MftVolume<std::fs::File>, ScanError> {
        let path = format!(r"\\.\{}:", letter.to_ascii_uppercase());
        // std opens with GENERIC_READ and shares read, write and delete, which
        // is what a volume handle in use by the system needs.
        let file = std::fs::OpenOptions::new().read(true).open(path)?;
        MftVolume::open(file)
    }
}
