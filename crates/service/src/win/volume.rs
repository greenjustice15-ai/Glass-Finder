//! NTFS volumes for the service: which there are, their USN journals, and
//! single MFT records as Windows holds them in memory.

use super::{is_win32, wide};
use crate::changes::changes_from_usn;
use crate::session::{FollowEnd, Host, JournalPosition};
use gf_engine::source::ntfs::FileReference;
use gf_engine::source::ntfs::entries::{RecordChange, RecordState};
use gf_engine::source::ntfs::usn::{UsnBuffer, UsnRecord};
use gf_engine::source::ntfs::volume::{
    DirectNtfs, MftVolume, RecordSource, ScanError, ScanProgress,
};
use gf_protocol::VolumeInfo;
use std::ffi::c_void;
use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{
    ERROR_JOURNAL_DELETE_IN_PROGRESS, ERROR_JOURNAL_ENTRY_DELETED, ERROR_JOURNAL_NOT_ACTIVE,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, GetDriveTypeW, GetLogicalDrives,
    GetVolumeInformationW,
};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::Ioctl::{
    FSCTL_GET_NTFS_FILE_RECORD, FSCTL_QUERY_USN_JOURNAL, FSCTL_READ_USN_JOURNAL,
    NTFS_FILE_RECORD_INPUT_BUFFER, READ_USN_JOURNAL_DATA_V1, USN_JOURNAL_DATA_V2,
};
use windows_sys::Win32::System::WindowsProgramming::DRIVE_FIXED;

/// How often a quiet journal is polled.
const POLL: Duration = Duration::from_millis(500);
/// How long a follower may stay silent: then it sends an empty change list
/// (with the current USN), which also tells whether the client is still
/// there.
const HEARTBEAT: Duration = Duration::from_secs(10);
/// Bytes per journal read.
const JOURNAL_READ: usize = 256 << 10;

/// Opens `\\.\X:` for reading (administrators and SYSTEM only).
///
/// # Errors
///
/// When the volume cannot be opened.
pub fn open_volume(letter: u8) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .open(format!(r"\\.\{}:", char::from(letter)))
}

/// Sends a control code; returns the bytes written to `output`.
fn ioctl(volume: &File, code: u32, input: &[u8], output: &mut [u64]) -> io::Result<usize> {
    let mut returned = 0u32;
    // SAFETY: an open volume handle; `input` and `output` are valid for the
    // given sizes (output as 8-byte aligned words); synchronous, so no
    // OVERLAPPED.
    let ok = unsafe {
        DeviceIoControl(
            volume.as_raw_handle(),
            code,
            input.as_ptr().cast::<c_void>(),
            input.len() as u32,
            output.as_mut_ptr().cast::<c_void>(),
            (output.len() * 8) as u32,
            &mut returned,
            null_mut(),
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(returned as usize)
}

/// The bytes of a plain-old-data value.
fn bytes_of<T>(v: &T) -> &[u8] {
    // SAFETY: `T` is a `repr(C)` Win32 input struct without padding that
    // matters (only read by the driver); the slice covers exactly `v`.
    unsafe { std::slice::from_raw_parts((v as *const T).cast::<u8>(), size_of::<T>()) }
}

fn words_as_bytes(w: &[u64]) -> &[u8] {
    // SAFETY: any u64 slice is a valid byte slice of eight times the length.
    unsafe { std::slice::from_raw_parts(w.as_ptr().cast::<u8>(), w.len() * 8) }
}

/// A volume's USN journal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Journal {
    /// Its id (changes when the journal is deleted and created again).
    pub id: u64,
    /// The first USN it still holds.
    pub first_usn: i64,
    /// The USN it writes next.
    pub next_usn: i64,
}

/// The volume's journal; `None` when it has none.
///
/// # Errors
///
/// When the query fails otherwise.
pub fn query_journal(volume: &File) -> io::Result<Option<Journal>> {
    let mut out = vec![0u64; size_of::<USN_JOURNAL_DATA_V2>().div_ceil(8)];
    match ioctl(volume, FSCTL_QUERY_USN_JOURNAL, &[], &mut out) {
        Ok(_) => {
            let b = words_as_bytes(&out);
            let le = |at: usize| u64::from_le_bytes(b[at..at + 8].try_into().expect("8 bytes"));
            Ok(Some(Journal {
                id: le(0),
                first_usn: le(8) as i64,
                next_usn: le(16) as i64,
            }))
        }
        Err(e)
            if is_win32(&e, ERROR_JOURNAL_NOT_ACTIVE)
                || is_win32(&e, ERROR_JOURNAL_DELETE_IN_PROGRESS) =>
        {
            Ok(None)
        }
        Err(e) => Err(e),
    }
}

/// Reads journal records from `from` on, without waiting; the buffer starts
/// with the next USN to read (see [`UsnBuffer`]).
fn read_journal(volume: &File, journal: u64, from: i64, out: &mut [u64]) -> io::Result<usize> {
    let input = READ_USN_JOURNAL_DATA_V1 {
        StartUsn: from,
        ReasonMask: u32::MAX,
        ReturnOnlyOnClose: 0,
        Timeout: 0,
        BytesToWaitFor: 0,
        UsnJournalID: journal,
        MinMajorVersion: 2,
        MaxMajorVersion: 3,
    };
    ioctl(volume, FSCTL_READ_USN_JOURNAL, bytes_of(&input), out)
}

/// MFT records through `FSCTL_GET_NTFS_FILE_RECORD`: the copy Windows holds
/// in memory, so changes not yet written to the disk are seen.
struct LiveRecords<'a> {
    volume: &'a File,
    record_size: usize,
}

impl RecordSource for LiveRecords<'_> {
    fn fetch(&self, record: u64) -> Result<Option<Vec<u8>>, ScanError> {
        let input = NTFS_FILE_RECORD_INPUT_BUFFER {
            FileReferenceNumber: record as i64,
        };
        let mut out = vec![0u64; (12 + self.record_size).div_ceil(8) + 1];
        let n = ioctl(
            self.volume,
            FSCTL_GET_NTFS_FILE_RECORD,
            bytes_of(&input),
            &mut out,
        )?;
        let b = &words_as_bytes(&out)[..n];
        if b.len() < 12 {
            return Ok(None);
        }
        let got = u64::from_le_bytes(b[..8].try_into().expect("8 bytes"));
        // For a record not in use Windows returns the nearest one below.
        if got & FileReference::RECORD_MASK != record {
            return Ok(None);
        }
        let len = u32::from_le_bytes(b[8..12].try_into().expect("4 bytes")) as usize;
        Ok(b.get(12..12 + len).map(<[u8]>::to_vec))
    }

    fn fixups_may_be_applied(&self) -> bool {
        true
    }
}

/// The volumes of this machine: fixed NTFS drives with a drive letter.
#[derive(Debug, Default)]
pub struct NtfsHost;

fn volume_info(letter: u8) -> Option<VolumeInfo> {
    let root = wide(format!("{}:\\", char::from(letter)));
    // SAFETY: `root` is NUL-terminated.
    if unsafe { GetDriveTypeW(root.as_ptr()) } != DRIVE_FIXED {
        return None;
    }
    let mut fs = [0u16; 32];
    let mut serial = 0u32;
    // SAFETY: `root` is NUL-terminated; `fs` holds 32 units; the other
    // outputs are optional and null.
    let ok = unsafe {
        GetVolumeInformationW(
            root.as_ptr(),
            null_mut(),
            0,
            &mut serial,
            null_mut(),
            null_mut(),
            fs.as_mut_ptr(),
            fs.len() as u32,
        )
    };
    if ok == 0 {
        return None;
    }
    let end = fs.iter().position(|&c| c == 0).unwrap_or(fs.len());
    let file_system = String::from_utf16_lossy(&fs[..end]);
    if file_system != "NTFS" {
        return None;
    }
    let volume = open_volume(letter).ok()?;
    let mft = MftVolume::open(&volume).ok()?;
    let journal = query_journal(&volume).ok().flatten();
    Some(VolumeInfo {
        letter,
        serial: mft.boot().serial,
        file_system,
        journal_id: journal.map_or(0, |j| j.id),
        first_usn: journal.map_or(0, |j| j.first_usn),
        next_usn: journal.map_or(0, |j| j.next_usn),
        mft_records: mft.record_count(),
    })
}

impl Host for NtfsHost {
    fn volumes(&self) -> Vec<VolumeInfo> {
        // SAFETY: no arguments; returns a bit mask of the drive letters.
        let mask = unsafe { GetLogicalDrives() };
        (0..26u8)
            .filter(|i| mask & (1 << i) != 0)
            .filter_map(|i| volume_info(b'A' + i))
            .collect()
    }

    fn scan(
        &self,
        letter: u8,
        on_state: &mut dyn FnMut(RecordState) -> bool,
    ) -> Result<JournalPosition, String> {
        let letter = letter.to_ascii_uppercase();
        if !letter.is_ascii_uppercase() {
            return Err("not a drive letter".into());
        }
        let volume = open_volume(letter).map_err(|e| format!("{}: {e}", char::from(letter)))?;
        let at = query_journal(&volume)
            .map_err(|e| format!("journal of {}: {e}", char::from(letter)))?
            .map(|j| JournalPosition {
                journal_id: j.id,
                next_usn: j.next_usn,
            })
            .unwrap_or_default();
        let mft = DirectNtfs::open_drive(char::from(letter)).map_err(|e| e.to_string())?;
        let cancel = AtomicBool::new(false);
        mft.scan_records(8 << 20, &ScanProgress::default(), &cancel, &mut |s| {
            if !on_state(s) {
                cancel.store(true, Ordering::Relaxed);
            }
        })
        .map_err(|e| e.to_string())?;
        Ok(at)
    }

    fn follow(
        &self,
        letter: u8,
        journal_id: u64,
        from_usn: i64,
        on_changes: &mut dyn FnMut(i64, &[RecordChange]) -> bool,
    ) -> Result<FollowEnd, String> {
        let name = char::from(letter);
        let volume = open_volume(letter).map_err(|e| format!("{name}: {e}"))?;
        let mft = MftVolume::open(&volume).map_err(|e| e.to_string())?;
        let live = LiveRecords {
            volume: &volume,
            record_size: mft.boot().record_size as usize,
        };
        let mut buf = vec![0u64; JOURNAL_READ / 8];
        let mut usn = from_usn;
        let mut quiet = Instant::now();
        loop {
            match query_journal(&volume) {
                Ok(Some(j)) if j.id == journal_id && (j.first_usn..=j.next_usn).contains(&usn) => {}
                Ok(_) => return Ok(FollowEnd::JournalGone),
                Err(e) => return Err(format!("journal of {name}: {e}")),
            }
            let n = match read_journal(&volume, journal_id, usn, &mut buf) {
                Ok(n) => n,
                Err(e)
                    if [
                        ERROR_JOURNAL_ENTRY_DELETED,
                        ERROR_JOURNAL_NOT_ACTIVE,
                        ERROR_JOURNAL_DELETE_IN_PROGRESS,
                    ]
                    .iter()
                    .any(|&c| is_win32(&e, c)) =>
                {
                    return Ok(FollowEnd::JournalGone);
                }
                Err(e) => return Err(format!("journal of {name}: {e}")),
            };
            let bytes = &words_as_bytes(&buf)[..n];
            let parsed = UsnBuffer::parse(bytes).map_err(|e| e.to_string())?;
            let next = parsed.next as i64;
            if next == usn {
                if quiet.elapsed() >= HEARTBEAT {
                    if !on_changes(usn, &[]) {
                        return Ok(FollowEnd::Closed);
                    }
                    quiet = Instant::now();
                }
                std::thread::sleep(POLL);
                continue;
            }
            let records: Vec<_> = parsed
                .records()
                .filter_map(|r| match r {
                    Ok(UsnRecord::Change(c)) => Some(c),
                    _ => None,
                })
                .collect();
            let t = changes_from_usn(&records, &mut |r| mft.read_state_from(r, &live));
            usn = next;
            let send = !t.changes.is_empty() || quiet.elapsed() >= HEARTBEAT;
            if send {
                if !on_changes(usn, &t.changes) {
                    return Ok(FollowEnd::Closed);
                }
                quiet = Instant::now();
            }
        }
    }
}
