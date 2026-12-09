//! MFT FILE records.
//!
//! A record is `record_size` bytes (1024 or 4096): a header, then attributes
//! until the end marker `0xFFFFFFFF`. Before parsing, the update sequence
//! fixups are applied: NTFS stores a counter in the last two bytes of every
//! 512-byte stride and keeps the real bytes in the update sequence array, so a
//! torn write is detected ([`apply_fixups`]).
//!
//! [`FileRecord::parse`] reads what the index needs:
//!
//! | Attribute | Type | What is kept |
//! |---|---|---|
//! | `$STANDARD_INFORMATION` | 0x10 | dates and file attributes ([`StandardInformation`]) |
//! | `$ATTRIBUTE_LIST` | 0x20 | where attributes of a large record live ([`AttributeList`]) |
//! | `$FILE_NAME` | 0x30 | every name with its parent and namespace ([`FileName`]) |
//! | `$DATA` (unnamed) | 0x80 | size; data runs on request ([`DataAttribute`], [`DataExtent`]) |
//!
//! Named `$DATA` streams (alternate data streams) and other attributes are
//! skipped.

use super::runs::{DataRun, decode_runs};
use super::{FileReference, ParseError, bytes_at, u8_at, u16_at, u32_at, u64_at, utf16_at};

/// Fixups are applied per 512-byte stride, whatever the sector size.
pub const FIXUP_STRIDE: usize = 512;

/// Attribute type codes.
pub mod attr {
    /// `$STANDARD_INFORMATION`.
    pub const STANDARD_INFORMATION: u32 = 0x10;
    /// `$ATTRIBUTE_LIST`.
    pub const ATTRIBUTE_LIST: u32 = 0x20;
    /// `$FILE_NAME`.
    pub const FILE_NAME: u32 = 0x30;
    /// `$DATA`.
    pub const DATA: u32 = 0x80;
    /// `$INDEX_ROOT`.
    pub const INDEX_ROOT: u32 = 0x90;
    /// End of the attributes.
    pub const END: u32 = 0xFFFF_FFFF;
}

/// Record header flags.
pub mod record_flags {
    /// The record is in use.
    pub const IN_USE: u16 = 0x0001;
    /// The record is a directory (it has a file name index).
    pub const DIRECTORY: u16 = 0x0002;
}

/// `$FILE_NAME` flag: the file has a file name index (is a directory).
pub const FILE_NAME_DIRECTORY: u32 = 0x1000_0000;

/// Windows `FILE_ATTRIBUTE_DIRECTORY`.
pub const ATTRIBUTE_DIRECTORY: u32 = 0x10;

/// Applies the update sequence fixups in place.
///
/// # Errors
///
/// [`ParseError::FixupMismatch`] if a stride's last two bytes do not match
/// the update sequence number, [`ParseError::Corrupt`] if the array does not
/// fit the buffer.
pub fn apply_fixups(buf: &mut [u8]) -> Result<(), ParseError> {
    fixups(buf, false)
}

/// [`apply_fixups`]; with `may_be_applied`, a stride end that does not hold
/// the update sequence number is taken as already fixed up (records that
/// Windows returns from memory) instead of torn.
fn fixups(buf: &mut [u8], may_be_applied: bool) -> Result<(), ParseError> {
    let bad = ParseError::Corrupt("update sequence array");
    let usa_offset = usize::from(u16_at(buf, 4).ok_or(bad)?);
    let usa_count = usize::from(u16_at(buf, 6).ok_or(bad)?);
    let strides = usa_count.checked_sub(1).ok_or(bad)?;
    // The array must lie in the first stride, before its fixup position, and
    // cover at least one stride but no more than the buffer.
    if strides == 0
        || strides * FIXUP_STRIDE > buf.len()
        || usa_offset < 8
        || usa_offset + 2 * usa_count > FIXUP_STRIDE - 2
    {
        return Err(bad);
    }
    let usn = [buf[usa_offset], buf[usa_offset + 1]];
    for i in 0..strides {
        let pos = i * FIXUP_STRIDE + FIXUP_STRIDE - 2;
        if buf[pos..pos + 2] != usn {
            if may_be_applied {
                continue;
            }
            return Err(ParseError::FixupMismatch);
        }
        let src = usa_offset + 2 + 2 * i;
        buf[pos] = buf[src];
        buf[pos + 1] = buf[src + 1];
    }
    Ok(())
}

/// What to decode besides the defaults.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ParseOptions {
    /// Decode the data runs of non-resident unnamed `$DATA` attributes into
    /// [`FileRecord::data_extents`] (needed for `$MFT` itself, not for the
    /// index).
    pub data_runs: bool,
    /// The record may come with its fixups already applied (from
    /// `FSCTL_GET_NTFS_FILE_RECORD`, which returns the copy in memory): a
    /// stride end without the update sequence number is then taken as fixed
    /// up instead of torn. Should it hold that number by chance (1 in 65 536)
    /// while the record changed in memory since the last write, its last two
    /// bytes come out stale.
    pub fixups_may_be_applied: bool,
}

/// `$STANDARD_INFORMATION`: the dates and attributes Windows shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StandardInformation {
    /// Date created (FILETIME).
    pub created: u64,
    /// Date modified (FILETIME).
    pub modified: u64,
    /// Date the MFT record changed (FILETIME).
    pub record_changed: u64,
    /// Date accessed (FILETIME).
    pub accessed: u64,
    /// Windows file attributes (without the directory bit, which NTFS keeps
    /// in the record header).
    pub attributes: u32,
}

/// `$FILE_NAME` namespace.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Namespace {
    /// Case-sensitive POSIX name (any characters but `/` and NUL).
    Posix,
    /// Win32 long name, with a separate DOS name.
    Win32,
    /// DOS 8.3 short name of a Win32 name.
    Dos,
    /// A name that is valid as both Win32 and DOS name (one attribute).
    Win32AndDos,
}

impl Namespace {
    fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Posix),
            1 => Some(Self::Win32),
            2 => Some(Self::Dos),
            3 => Some(Self::Win32AndDos),
            _ => None,
        }
    }

    /// True for the 8.3 short name that only accompanies a long name. Every
    /// other namespace is a name the file is listed under.
    pub fn is_dos_only(self) -> bool {
        self == Self::Dos
    }
}

/// `$FILE_NAME`: one name of the file in one directory. A file with hard
/// links has one per link (plus DOS names).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileName {
    /// The directory holding this name.
    pub parent: FileReference,
    /// Namespace of the name.
    pub namespace: Namespace,
    /// The name, UTF-16 as stored (1 to 255 units).
    pub name: Vec<u16>,
    /// `$FILE_NAME` flags: file attributes as of the last name change, plus
    /// [`FILE_NAME_DIRECTORY`].
    pub flags: u32,
    /// Date modified as of the last name change (FILETIME).
    pub modified: u64,
    /// Date created as of the last name change (FILETIME).
    pub created: u64,
    /// Data size as of the last name change.
    pub size: u64,
}

/// The unnamed `$DATA` attribute's sizes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DataAttribute {
    /// The file size.
    pub size: u64,
    /// Bytes allocated on the volume (0 when resident).
    pub allocated: u64,
    /// Bytes written; reads past this return zeros.
    pub initialized: u64,
    /// The data lives inside the record.
    pub resident: bool,
}

/// One extent of a non-resident unnamed `$DATA`: its virtual clusters
/// `lowest_vcn..=highest_vcn` and their runs. A large file's runs can be
/// split over several records (through `$ATTRIBUTE_LIST`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataExtent {
    /// First virtual cluster of the extent.
    pub lowest_vcn: u64,
    /// Last virtual cluster of the extent.
    pub highest_vcn: u64,
    /// The runs.
    pub runs: Vec<DataRun>,
}

/// One `$ATTRIBUTE_LIST` entry: an attribute of this file and the record that
/// holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttributeListEntry {
    /// Attribute type.
    pub attr_type: u32,
    /// First virtual cluster of the attribute extent (0 for resident ones).
    pub lowest_vcn: u64,
    /// The record holding the attribute.
    pub record: FileReference,
    /// Attribute id inside that record.
    pub attr_id: u16,
    /// Attribute name (empty for the unnamed `$DATA`).
    pub name: Vec<u16>,
}

/// `$ATTRIBUTE_LIST`, present when a file's attributes do not fit one record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AttributeList {
    /// The list was inside the record.
    Resident(Vec<AttributeListEntry>),
    /// The list is stored in clusters: read `size` bytes along `runs`, then
    /// [`parse_attribute_list`].
    NonResident {
        /// The list's data runs.
        runs: Vec<DataRun>,
        /// The list's length in bytes.
        size: u64,
    },
}

/// A parsed FILE record.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileRecord {
    /// The record's own number, from the header (Windows XP and later
    /// layout); `None` for the older, shorter header.
    pub record_number: Option<u64>,
    /// Sequence number: incremented each time the record is reused.
    pub sequence: u16,
    /// Number of hard links (directory entries) as NTFS counts them.
    pub link_count: u16,
    /// Header flags ([`record_flags`]).
    pub flags: u16,
    /// For an extension record, the base record it belongs to; `None` for a
    /// base record.
    pub base: Option<FileReference>,
    /// `$STANDARD_INFORMATION`, if in this record.
    pub standard: Option<StandardInformation>,
    /// Every `$FILE_NAME` in this record, in attribute order.
    pub names: Vec<FileName>,
    /// The unnamed `$DATA` sizes, if this record holds its first extent (or
    /// the resident data).
    pub data: Option<DataAttribute>,
    /// The unnamed `$DATA` extents in this record, with
    /// [`ParseOptions::data_runs`].
    pub data_extents: Vec<DataExtent>,
    /// `$ATTRIBUTE_LIST`, if present.
    pub attribute_list: Option<AttributeList>,
}

impl FileRecord {
    /// True when the record is in use.
    pub fn in_use(&self) -> bool {
        self.flags & record_flags::IN_USE != 0
    }

    /// True for a directory.
    pub fn is_directory(&self) -> bool {
        self.flags & record_flags::DIRECTORY != 0
            || self
                .names
                .iter()
                .any(|n| n.flags & FILE_NAME_DIRECTORY != 0)
    }

    /// The names the file is listed under: every `$FILE_NAME` except DOS
    /// short names, without repeats (same parent and name).
    pub fn listed_names(&self) -> impl Iterator<Item = &FileName> {
        self.names.iter().enumerate().filter_map(|(i, n)| {
            let repeat = self.names[..i]
                .iter()
                .any(|m| !m.namespace.is_dos_only() && m.parent == n.parent && m.name == n.name);
            (!n.namespace.is_dos_only() && !repeat).then_some(n)
        })
    }

    /// Applies the fixups to `buf` (in place) and parses the record.
    ///
    /// # Errors
    ///
    /// [`ParseError::NotAFileRecord`] for anything not starting with `FILE`
    /// (unused records are usually zeroed), [`ParseError::BadRecord`] for
    /// `BAAD`, [`ParseError::FixupMismatch`] for a torn record, and
    /// [`ParseError::Corrupt`] when a header or attribute field does not fit.
    pub fn parse(buf: &mut [u8], options: ParseOptions) -> Result<Self, ParseError> {
        match buf.get(..4) {
            Some(b"FILE") => {}
            Some(b"BAAD") => return Err(ParseError::BadRecord),
            _ => return Err(ParseError::NotAFileRecord),
        }
        if buf.len() < 0x30 {
            return Err(ParseError::Corrupt("record header"));
        }
        fixups(buf, options.fixups_may_be_applied)?;
        let buf: &[u8] = buf;
        let bad = ParseError::Corrupt;
        let sequence = u16_at(buf, 0x10).ok_or(bad("record header"))?;
        let link_count = u16_at(buf, 0x12).ok_or(bad("record header"))?;
        let first_attr = usize::from(u16_at(buf, 0x14).ok_or(bad("record header"))?);
        let flags = u16_at(buf, 0x16).ok_or(bad("record header"))?;
        let used = u32_at(buf, 0x18).ok_or(bad("record header"))? as usize;
        let base = u64_at(buf, 0x20).ok_or(bad("record header"))?;
        let usa_offset = usize::from(u16_at(buf, 4).ok_or(bad("record header"))?);
        let record_number = (usa_offset >= 0x30)
            .then(|| u32_at(buf, 0x2C).map(u64::from))
            .flatten();
        if used > buf.len() || first_attr < 0x18 || first_attr >= used {
            return Err(bad("record header"));
        }
        let mut record = Self {
            record_number,
            sequence,
            link_count,
            flags,
            base: (base != 0).then(|| FileReference::from_u64(base)),
            ..Self::default()
        };

        let attrs = &buf[..used];
        let mut off = first_attr;
        loop {
            let attr_type = u32_at(attrs, off).ok_or(bad("attribute header"))?;
            if attr_type == attr::END {
                break;
            }
            let len = u32_at(attrs, off + 4).ok_or(bad("attribute header"))? as usize;
            if len < 0x18 || len > attrs.len() - off {
                return Err(bad("attribute length"));
            }
            let a = &attrs[off..off + len];
            record.read_attribute(attr_type, a, options)?;
            off += len;
        }
        Ok(record)
    }

    fn read_attribute(
        &mut self,
        attr_type: u32,
        a: &[u8],
        options: ParseOptions,
    ) -> Result<(), ParseError> {
        let bad = ParseError::Corrupt;
        let non_resident = u8_at(a, 8).ok_or(bad("attribute header"))? != 0;
        let name_len = usize::from(u8_at(a, 9).ok_or(bad("attribute header"))?);
        let name_off = usize::from(u16_at(a, 0x0A).ok_or(bad("attribute header"))?);
        if name_len > 0 && bytes_at(a, name_off, name_len * 2).is_none() {
            return Err(bad("attribute name"));
        }
        match attr_type {
            attr::STANDARD_INFORMATION if !non_resident => {
                let v = resident_value(a)?;
                if v.len() < 0x24 {
                    return Err(bad("$STANDARD_INFORMATION"));
                }
                self.standard = Some(StandardInformation {
                    created: u64_at(v, 0).unwrap_or_default(),
                    modified: u64_at(v, 8).unwrap_or_default(),
                    record_changed: u64_at(v, 0x10).unwrap_or_default(),
                    accessed: u64_at(v, 0x18).unwrap_or_default(),
                    attributes: u32_at(v, 0x20).unwrap_or_default(),
                });
            }
            attr::FILE_NAME if !non_resident => {
                let v = resident_value(a)?;
                self.names.push(parse_file_name(v)?);
            }
            attr::DATA if name_len == 0 => {
                if non_resident {
                    let nr = NonResident::parse(a)?;
                    if nr.lowest_vcn == 0 {
                        self.data = Some(DataAttribute {
                            size: nr.size,
                            allocated: nr.allocated,
                            initialized: nr.initialized,
                            resident: false,
                        });
                    }
                    if options.data_runs {
                        self.data_extents.push(DataExtent {
                            lowest_vcn: nr.lowest_vcn,
                            highest_vcn: nr.highest_vcn,
                            runs: decode_runs(nr.runs)?,
                        });
                    }
                } else {
                    let v = resident_value(a)?;
                    self.data = Some(DataAttribute {
                        size: v.len() as u64,
                        allocated: 0,
                        initialized: v.len() as u64,
                        resident: true,
                    });
                }
            }
            attr::ATTRIBUTE_LIST => {
                self.attribute_list = Some(if non_resident {
                    let nr = NonResident::parse(a)?;
                    AttributeList::NonResident {
                        runs: decode_runs(nr.runs)?,
                        size: nr.size,
                    }
                } else {
                    AttributeList::Resident(parse_attribute_list(resident_value(a)?)?)
                });
            }
            _ => {}
        }
        Ok(())
    }
}

/// The value of a resident attribute.
fn resident_value(a: &[u8]) -> Result<&[u8], ParseError> {
    let bad = ParseError::Corrupt("resident attribute value");
    let len = u32_at(a, 0x10).ok_or(bad)? as usize;
    let off = usize::from(u16_at(a, 0x14).ok_or(bad)?);
    bytes_at(a, off, len).ok_or(bad)
}

struct NonResident<'a> {
    lowest_vcn: u64,
    highest_vcn: u64,
    allocated: u64,
    size: u64,
    initialized: u64,
    runs: &'a [u8],
}

impl<'a> NonResident<'a> {
    fn parse(a: &'a [u8]) -> Result<Self, ParseError> {
        let bad = ParseError::Corrupt("non-resident attribute header");
        if a.len() < 0x40 {
            return Err(bad);
        }
        let lowest_vcn = u64_at(a, 0x10).ok_or(bad)?;
        let highest_vcn = u64_at(a, 0x18).ok_or(bad)?;
        let runs_off = usize::from(u16_at(a, 0x20).ok_or(bad)?);
        if runs_off < 0x40 || runs_off > a.len() {
            return Err(bad);
        }
        // An empty attribute has highest_vcn = -1 (all ones) and no runs.
        if highest_vcn != u64::MAX && highest_vcn < lowest_vcn {
            return Err(bad);
        }
        Ok(Self {
            lowest_vcn,
            highest_vcn,
            allocated: u64_at(a, 0x28).ok_or(bad)?,
            size: u64_at(a, 0x30).ok_or(bad)?,
            initialized: u64_at(a, 0x38).ok_or(bad)?,
            runs: &a[runs_off..],
        })
    }
}

fn parse_file_name(v: &[u8]) -> Result<FileName, ParseError> {
    let bad = ParseError::Corrupt("$FILE_NAME");
    let units = usize::from(u8_at(v, 0x40).ok_or(bad)?);
    let namespace = Namespace::from_u8(u8_at(v, 0x41).ok_or(bad)?).ok_or(bad)?;
    if units == 0 {
        return Err(bad);
    }
    Ok(FileName {
        parent: FileReference::from_u64(u64_at(v, 0).ok_or(bad)?),
        namespace,
        name: utf16_at(v, 0x42, units).ok_or(bad)?,
        flags: u32_at(v, 0x38).ok_or(bad)?,
        created: u64_at(v, 0x08).ok_or(bad)?,
        modified: u64_at(v, 0x10).ok_or(bad)?,
        size: u64_at(v, 0x30).ok_or(bad)?,
    })
}

/// Parses the entries of an attribute list's value.
///
/// # Errors
///
/// [`ParseError::Corrupt`] when an entry does not fit.
pub fn parse_attribute_list(v: &[u8]) -> Result<Vec<AttributeListEntry>, ParseError> {
    let bad = ParseError::Corrupt("$ATTRIBUTE_LIST");
    let mut out = Vec::new();
    let mut off = 0;
    // Entries are at least 0x1A bytes; a shorter tail is padding.
    while v.len() - off >= 0x1A {
        let attr_type = u32_at(v, off).ok_or(bad)?;
        if attr_type == attr::END || attr_type == 0 {
            break;
        }
        let len = usize::from(u16_at(v, off + 4).ok_or(bad)?);
        if len < 0x1A || len > v.len() - off {
            return Err(bad);
        }
        let e = &v[off..off + len];
        let name_len = usize::from(u8_at(e, 6).ok_or(bad)?);
        let name_off = usize::from(u8_at(e, 7).ok_or(bad)?);
        out.push(AttributeListEntry {
            attr_type,
            lowest_vcn: u64_at(e, 8).ok_or(bad)?,
            record: FileReference::from_u64(u64_at(e, 0x10).ok_or(bad)?),
            attr_id: u16_at(e, 0x18).ok_or(bad)?,
            name: if name_len == 0 {
                Vec::new()
            } else {
                utf16_at(e, name_off, name_len).ok_or(bad)?
            },
        });
        off += len;
    }
    Ok(out)
}
