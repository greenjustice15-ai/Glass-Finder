//! Reading NTFS volumes directly (M1.5): the on-disk structures and a source
//! that builds the index from the MFT.
//!
//! The parsers are pure functions over byte slices, so they build and are
//! tested on every platform:
//!
//! - [`boot`]: the volume boot sector (cluster size, MFT position, record size).
//! - [`runs`]: data runs (mapping pairs) of non-resident attributes.
//! - [`record`]: MFT FILE records: update sequence fixups, the record header,
//!   `$STANDARD_INFORMATION`, `$FILE_NAME`, `$DATA` sizes and runs,
//!   `$ATTRIBUTE_LIST`.
//! - [`usn`]: USN journal records (`USN_RECORD_V2`, `V3`, `V4`) and their change
//!   reasons, for the service that follows the journal (M1.6).
//!
//! [`volume`] puts them together over anything that can read at an offset
//! ([`volume::ReadAt`]): it finds `$MFT` through the boot sector, reads it
//! along its data runs in large sequential chunks, parses the records in
//! parallel and feeds a [`StoreBuilder`](crate::index::store::StoreBuilder).
//! On Windows, [`volume::DirectNtfs`] opens a drive (`\\.\C:`) for it, which
//! needs administrator rights. Tests run the same code over in-memory volume
//! images.
//!
//! [`entries`] turns record states (a base record merged with its extension
//! records) into index entries: in bulk for a whole scan, and one change at a
//! time through a [`VolumeMap`](entries::VolumeMap) from record numbers to
//! entry ids, which is how the index follows the USN journal (M1.6).
//!
//! None of these parsers panics on bad input: every offset and length read
//! from the disk is checked, and a record that does not fit is an error.

pub mod boot;
pub mod entries;
pub mod record;
pub mod runs;
pub mod usn;
pub mod volume;

#[cfg(test)]
mod fixture;
#[cfg(test)]
mod tests;

use std::fmt;

/// An NTFS file reference: the MFT record number (48 bits) and the record's
/// sequence number, which NTFS increments whenever it reuses the record.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FileReference {
    /// MFT record number, below 2^48.
    pub record: u64,
    /// Sequence number of the record when the reference was made.
    pub sequence: u16,
}

impl FileReference {
    /// Mask of the record number in the packed form.
    pub const RECORD_MASK: u64 = (1 << 48) - 1;

    /// Unpacks the 64-bit form (record in the low 48 bits, sequence above).
    pub const fn from_u64(v: u64) -> Self {
        Self {
            record: v & Self::RECORD_MASK,
            sequence: (v >> 48) as u16,
        }
    }

    /// The packed 64-bit form.
    pub const fn to_u64(self) -> u64 {
        (self.record & Self::RECORD_MASK) | ((self.sequence as u64) << 48)
    }
}

/// Why bytes read from a volume could not be parsed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParseError {
    /// The boot sector is not an NTFS boot sector.
    NotNtfs,
    /// The record does not start with `FILE`: an unused (zeroed) record or
    /// other data.
    NotAFileRecord,
    /// The record starts with `BAAD`: NTFS found an incomplete
    /// multi-sector write in it.
    BadRecord,
    /// The last two bytes of a 512-byte stride do not match the update
    /// sequence number: the record was torn by an incomplete write.
    FixupMismatch,
    /// A field is out of range; the text names it.
    Corrupt(&'static str),
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotNtfs => f.write_str("not an NTFS boot sector"),
            Self::NotAFileRecord => f.write_str("not a FILE record"),
            Self::BadRecord => f.write_str("record marked BAAD"),
            Self::FixupMismatch => f.write_str("update sequence mismatch (torn write)"),
            Self::Corrupt(what) => write!(f, "corrupt {what}"),
        }
    }
}

impl std::error::Error for ParseError {}

// ----- little-endian reads that never panic ----------------------------------

pub(crate) fn bytes_at(b: &[u8], off: usize, len: usize) -> Option<&[u8]> {
    b.get(off..off.checked_add(len)?)
}

pub(crate) fn u8_at(b: &[u8], off: usize) -> Option<u8> {
    b.get(off).copied()
}

pub(crate) fn u16_at(b: &[u8], off: usize) -> Option<u16> {
    let s = bytes_at(b, off, 2)?;
    Some(u16::from_le_bytes([s[0], s[1]]))
}

pub(crate) fn u32_at(b: &[u8], off: usize) -> Option<u32> {
    let s = bytes_at(b, off, 4)?;
    Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

pub(crate) fn u64_at(b: &[u8], off: usize) -> Option<u64> {
    let s = bytes_at(b, off, 8)?;
    let mut a = [0u8; 8];
    a.copy_from_slice(s);
    Some(u64::from_le_bytes(a))
}

pub(crate) fn utf16_at(b: &[u8], off: usize, units: usize) -> Option<Vec<u16>> {
    let s = bytes_at(b, off, units.checked_mul(2)?)?;
    Some(
        s.as_chunks::<2>()
            .0
            .iter()
            .map(|&c| u16::from_le_bytes(c))
            .collect(),
    )
}
