//! USN change journal records, as `FSCTL_READ_USN_JOURNAL` and
//! `FSCTL_ENUM_USN_DATA` return them (for the service, M1.6).
//!
//! Both controls return a buffer that starts with a 64-bit value (the next USN
//! or the next file reference to ask for), followed by records, each 8-byte
//! aligned and `RecordLength` long. [`UsnBuffer::parse`] splits such a buffer;
//! [`parse_record`] reads one record.
//!
//! | Version | File ids | Content |
//! |---|---|---|
//! | 2 | 64-bit | change reasons, attributes, name |
//! | 3 | 128-bit | the same (ReFS, and NTFS when asked for) |
//! | 4 | 128-bit | ranges of the file that changed (range tracking), no name |

use super::{FileReference, ParseError, u16_at, u32_at, u64_at, utf16_at};
use std::fmt;

/// A 128-bit file id (V3 and V4 records). On NTFS the high 64 bits are zero
/// and the low 64 bits are the [`FileReference`]; ReFS uses all 128 bits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FileId(pub u128);

impl FileId {
    /// The NTFS file reference, when the id has one (high 64 bits zero).
    pub fn ntfs(self) -> Option<FileReference> {
        (self.0 >> 64 == 0).then(|| FileReference::from_u64(self.0 as u64))
    }
}

impl From<FileReference> for FileId {
    fn from(r: FileReference) -> Self {
        Self(u128::from(r.to_u64()))
    }
}

/// `USN_REASON_*` bits: what happened to the file since it was opened, as
/// accumulated until the record was written.
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Reason(pub u32);

impl Reason {
    /// The unnamed data stream was overwritten.
    pub const DATA_OVERWRITE: Self = Self(0x0000_0001);
    /// The unnamed data stream grew.
    pub const DATA_EXTEND: Self = Self(0x0000_0002);
    /// The unnamed data stream was truncated.
    pub const DATA_TRUNCATION: Self = Self(0x0000_0004);
    /// A named data stream was overwritten.
    pub const NAMED_DATA_OVERWRITE: Self = Self(0x0000_0010);
    /// A named data stream grew.
    pub const NAMED_DATA_EXTEND: Self = Self(0x0000_0020);
    /// A named data stream was truncated.
    pub const NAMED_DATA_TRUNCATION: Self = Self(0x0000_0040);
    /// The file or folder was created.
    pub const FILE_CREATE: Self = Self(0x0000_0100);
    /// The file or folder was deleted.
    pub const FILE_DELETE: Self = Self(0x0000_0200);
    /// Extended attributes changed.
    pub const EA_CHANGE: Self = Self(0x0000_0400);
    /// The security descriptor changed.
    pub const SECURITY_CHANGE: Self = Self(0x0000_0800);
    /// Renamed: the record carries the old name and parent.
    pub const RENAME_OLD_NAME: Self = Self(0x0000_1000);
    /// Renamed: the record carries the new name and parent.
    pub const RENAME_NEW_NAME: Self = Self(0x0000_2000);
    /// The not-content-indexed attribute changed.
    pub const INDEXABLE_CHANGE: Self = Self(0x0000_4000);
    /// Attributes or dates changed.
    pub const BASIC_INFO_CHANGE: Self = Self(0x0000_8000);
    /// A hard link was added or removed.
    pub const HARD_LINK_CHANGE: Self = Self(0x0001_0000);
    /// Compression changed.
    pub const COMPRESSION_CHANGE: Self = Self(0x0002_0000);
    /// Encryption changed.
    pub const ENCRYPTION_CHANGE: Self = Self(0x0004_0000);
    /// The object id changed.
    pub const OBJECT_ID_CHANGE: Self = Self(0x0008_0000);
    /// The reparse point changed.
    pub const REPARSE_POINT_CHANGE: Self = Self(0x0010_0000);
    /// A named stream was added, removed or renamed.
    pub const STREAM_CHANGE: Self = Self(0x0020_0000);
    /// A transacted change (TxF).
    pub const TRANSACTED_CHANGE: Self = Self(0x0040_0000);
    /// The integrity stream setting changed (ReFS).
    pub const INTEGRITY_CHANGE: Self = Self(0x0080_0000);
    /// The desired storage class changed.
    pub const DESIRED_STORAGE_CLASS_CHANGE: Self = Self(0x0100_0000);
    /// The file was closed: the reasons are final for this round.
    pub const CLOSE: Self = Self(0x8000_0000);

    const NAMES: [(u32, &'static str); 24] = [
        (0x0000_0001, "DATA_OVERWRITE"),
        (0x0000_0002, "DATA_EXTEND"),
        (0x0000_0004, "DATA_TRUNCATION"),
        (0x0000_0010, "NAMED_DATA_OVERWRITE"),
        (0x0000_0020, "NAMED_DATA_EXTEND"),
        (0x0000_0040, "NAMED_DATA_TRUNCATION"),
        (0x0000_0100, "FILE_CREATE"),
        (0x0000_0200, "FILE_DELETE"),
        (0x0000_0400, "EA_CHANGE"),
        (0x0000_0800, "SECURITY_CHANGE"),
        (0x0000_1000, "RENAME_OLD_NAME"),
        (0x0000_2000, "RENAME_NEW_NAME"),
        (0x0000_4000, "INDEXABLE_CHANGE"),
        (0x0000_8000, "BASIC_INFO_CHANGE"),
        (0x0001_0000, "HARD_LINK_CHANGE"),
        (0x0002_0000, "COMPRESSION_CHANGE"),
        (0x0004_0000, "ENCRYPTION_CHANGE"),
        (0x0008_0000, "OBJECT_ID_CHANGE"),
        (0x0010_0000, "REPARSE_POINT_CHANGE"),
        (0x0020_0000, "STREAM_CHANGE"),
        (0x0040_0000, "TRANSACTED_CHANGE"),
        (0x0080_0000, "INTEGRITY_CHANGE"),
        (0x0100_0000, "DESIRED_STORAGE_CLASS_CHANGE"),
        (0x8000_0000, "CLOSE"),
    ];

    /// True when every bit of `other` is set.
    pub fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// True when any bit of `other` is set.
    pub fn intersects(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }

    /// True when the change can alter what the index holds for the entry:
    /// its existence, name, parent, size, dates or attributes. Security,
    /// object id, named streams and the like do not.
    pub fn affects_index(self) -> bool {
        const INDEX: u32 = 0x0000_0007 // data size and dates
            | 0x0000_0100 // created
            | 0x0000_0200 // deleted
            | 0x0000_3000 // renamed
            | 0x0000_4000 // attribute bit
            | 0x0000_8000 // dates, attributes
            | 0x0001_0000 // hard links
            | 0x0006_0000 // compression, encryption attributes
            | 0x0010_0000; // reparse point attribute
        self.0 & INDEX != 0
    }
}

impl std::ops::BitOr for Reason {
    type Output = Self;
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

impl fmt::Debug for Reason {
    /// The set bits by name, joined with `|`; unknown bits in hex.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut rest = self.0;
        let mut first = true;
        for (bit, name) in Self::NAMES {
            if rest & bit != 0 {
                if !first {
                    f.write_str("|")?;
                }
                f.write_str(name)?;
                first = false;
                rest &= !bit;
            }
        }
        if rest != 0 || first {
            if !first {
                f.write_str("|")?;
            }
            write!(f, "{rest:#x}")?;
        }
        Ok(())
    }
}

/// A V2 or V3 record: one change to one name of a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsnChange {
    /// Major version, 2 or 3.
    pub version: u16,
    /// The file (V2 ids are widened).
    pub file: FileId,
    /// The folder holding this name.
    pub parent: FileId,
    /// The record's USN (its position in the journal).
    pub usn: i64,
    /// When the record was written (FILETIME).
    pub timestamp: u64,
    /// What changed.
    pub reason: Reason,
    /// `USN_SOURCE_*` bits (changes made by the system, not the user).
    pub source_info: u32,
    /// Security id of the file.
    pub security_id: u32,
    /// Windows file attributes, the directory bit included.
    pub attributes: u32,
    /// The file name (this name only, no path).
    pub name: Vec<u16>,
}

/// A byte range of a file that changed (V4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UsnExtent {
    /// Offset of the range.
    pub offset: i64,
    /// Length of the range.
    pub length: i64,
}

/// A V4 record: ranges of a file's data that changed (written only with range
/// tracking on, besides the V3 record).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsnRanges {
    /// The file.
    pub file: FileId,
    /// The folder holding the file.
    pub parent: FileId,
    /// The record's USN.
    pub usn: i64,
    /// What changed.
    pub reason: Reason,
    /// `USN_SOURCE_*` bits.
    pub source_info: u32,
    /// Extents in later records for the same change (0 in the last one).
    pub remaining_extents: u32,
    /// The ranges.
    pub extents: Vec<UsnExtent>,
}

/// One record of any supported version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UsnRecord {
    /// `USN_RECORD_V2` or `USN_RECORD_V3`.
    Change(UsnChange),
    /// `USN_RECORD_V4`.
    Ranges(UsnRanges),
}

impl UsnRecord {
    /// The record's USN.
    pub fn usn(&self) -> i64 {
        match self {
            Self::Change(c) => c.usn,
            Self::Ranges(r) => r.usn,
        }
    }
}

/// Smallest record header (`RecordLength`, versions).
const COMMON_HEADER: usize = 8;

/// Parses the record at the start of `b`; returns it and its length
/// (`RecordLength`, the step to the next record).
///
/// # Errors
///
/// [`ParseError::Corrupt`] for an unknown major version, a length that is
/// too small or larger than `b`, or a name outside the record.
pub fn parse_record(b: &[u8]) -> Result<(UsnRecord, usize), ParseError> {
    let bad = ParseError::Corrupt;
    let len = u32_at(b, 0).ok_or(bad("USN record length"))? as usize;
    let major = u16_at(b, 4).ok_or(bad("USN record length"))?;
    if len < COMMON_HEADER || len > b.len() {
        return Err(bad("USN record length"));
    }
    let r = &b[..len];
    let record = match major {
        2 => {
            if len < 0x3C {
                return Err(bad("USN record length"));
            }
            UsnRecord::Change(UsnChange {
                version: 2,
                file: FileId(u128::from(u64_at(r, 8).ok_or(bad("USN record"))?)),
                parent: FileId(u128::from(u64_at(r, 0x10).ok_or(bad("USN record"))?)),
                usn: u64_at(r, 0x18).ok_or(bad("USN record"))? as i64,
                timestamp: u64_at(r, 0x20).ok_or(bad("USN record"))?,
                reason: Reason(u32_at(r, 0x28).ok_or(bad("USN record"))?),
                source_info: u32_at(r, 0x2C).ok_or(bad("USN record"))?,
                security_id: u32_at(r, 0x30).ok_or(bad("USN record"))?,
                attributes: u32_at(r, 0x34).ok_or(bad("USN record"))?,
                name: name(r, 0x38, 0x3C)?,
            })
        }
        3 => {
            if len < 0x4C {
                return Err(bad("USN record length"));
            }
            UsnRecord::Change(UsnChange {
                version: 3,
                file: id128(r, 8)?,
                parent: id128(r, 0x18)?,
                usn: u64_at(r, 0x28).ok_or(bad("USN record"))? as i64,
                timestamp: u64_at(r, 0x30).ok_or(bad("USN record"))?,
                reason: Reason(u32_at(r, 0x38).ok_or(bad("USN record"))?),
                source_info: u32_at(r, 0x3C).ok_or(bad("USN record"))?,
                security_id: u32_at(r, 0x40).ok_or(bad("USN record"))?,
                attributes: u32_at(r, 0x44).ok_or(bad("USN record"))?,
                name: name(r, 0x48, 0x4C)?,
            })
        }
        4 => {
            if len < 0x40 {
                return Err(bad("USN record length"));
            }
            let count = usize::from(u16_at(r, 0x3C).ok_or(bad("USN record"))?);
            let size = usize::from(u16_at(r, 0x3E).ok_or(bad("USN record"))?);
            if count > 0 && size < 16 {
                return Err(bad("USN record extents"));
            }
            let mut extents = Vec::with_capacity(count.min(len / 16));
            for i in 0..count {
                let at = 0x40 + i * size;
                extents.push(UsnExtent {
                    offset: u64_at(r, at).ok_or(bad("USN record extents"))? as i64,
                    length: u64_at(r, at + 8).ok_or(bad("USN record extents"))? as i64,
                });
            }
            UsnRecord::Ranges(UsnRanges {
                file: id128(r, 8)?,
                parent: id128(r, 0x18)?,
                usn: u64_at(r, 0x28).ok_or(bad("USN record"))? as i64,
                reason: Reason(u32_at(r, 0x30).ok_or(bad("USN record"))?),
                source_info: u32_at(r, 0x34).ok_or(bad("USN record"))?,
                remaining_extents: u32_at(r, 0x38).ok_or(bad("USN record"))?,
                extents,
            })
        }
        _ => return Err(bad("USN record version")),
    };
    Ok((record, len))
}

fn id128(r: &[u8], at: usize) -> Result<FileId, ParseError> {
    let bad = ParseError::Corrupt("USN record");
    let lo = u64_at(r, at).ok_or(bad)?;
    let hi = u64_at(r, at + 8).ok_or(bad)?;
    Ok(FileId(u128::from(lo) | (u128::from(hi) << 64)))
}

/// The name given by the length (bytes) and offset fields at `len_at`, and
/// `len_at + 2`.
fn name(r: &[u8], len_at: usize, min_offset: usize) -> Result<Vec<u16>, ParseError> {
    let bad = ParseError::Corrupt("USN record name");
    let bytes = usize::from(u16_at(r, len_at).ok_or(bad)?);
    let off = usize::from(u16_at(r, len_at + 2).ok_or(bad)?);
    if bytes % 2 != 0 || off < min_offset {
        return Err(bad);
    }
    utf16_at(r, off, bytes / 2).ok_or(bad)
}

/// The output buffer of `FSCTL_READ_USN_JOURNAL` or `FSCTL_ENUM_USN_DATA`.
#[derive(Clone, Copy, Debug)]
pub struct UsnBuffer<'a> {
    /// The leading value: the next USN to read from (`READ_USN_JOURNAL`) or
    /// the next file reference to enumerate from (`ENUM_USN_DATA`).
    pub next: u64,
    records: &'a [u8],
}

impl<'a> UsnBuffer<'a> {
    /// Splits off the leading 64-bit value.
    ///
    /// # Errors
    ///
    /// [`ParseError::Corrupt`] when the buffer is shorter than 8 bytes.
    pub fn parse(buf: &'a [u8]) -> Result<Self, ParseError> {
        let next = u64_at(buf, 0).ok_or(ParseError::Corrupt("USN buffer"))?;
        Ok(Self {
            next,
            records: &buf[8..],
        })
    }

    /// The records in order. After an error the iterator ends.
    pub fn records(&self) -> UsnRecords<'a> {
        UsnRecords {
            rest: self.records,
            failed: false,
        }
    }
}

/// Iterator over the records of a [`UsnBuffer`].
#[derive(Clone, Debug)]
pub struct UsnRecords<'a> {
    rest: &'a [u8],
    failed: bool,
}

impl Iterator for UsnRecords<'_> {
    type Item = Result<UsnRecord, ParseError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.failed || self.rest.is_empty() {
            return None;
        }
        match parse_record(self.rest) {
            Ok((record, len)) => {
                // Records are 8-byte aligned; the last one may lack padding.
                let step = len.next_multiple_of(8).min(self.rest.len());
                self.rest = &self.rest[step..];
                Some(Ok(record))
            }
            Err(e) => {
                self.failed = true;
                Some(Err(e))
            }
        }
    }
}
