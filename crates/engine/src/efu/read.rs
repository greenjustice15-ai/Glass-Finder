//! EFU reading.

use super::csv::{CsvReader, field};
use super::date::parse_date;
use crate::index::store::{
    ATTRIBUTE_DIRECTORY, BuildEntry, BuildReport, ColumnConfig, Kind, Meta, Name, NameError, Store,
    StoreBuilder, StoreError, UNKNOWN_ATTRIBUTES, UNKNOWN_U64, flags,
};
use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt;
use std::hash::{BuildHasherDefault, Hasher};

/// How to read an EFU file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EfuReadOptions {
    /// Optional columns the store keeps; values of other columns are dropped.
    pub columns: ColumnConfig,
    /// The folder holding the EFU file, as an absolute Windows path
    /// (`D:\Lists`). Relative filenames resolve against it, and a filename
    /// starting with a single `\` against its root (`D:`). Without it, rows
    /// with such filenames are skipped.
    pub base_dir: Option<String>,
}

/// Why a row was skipped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SkipReason {
    /// The `Filename` cell is empty.
    EmptyFilename,
    /// A relative filename (or one starting with `\`) and no base folder.
    RelativeWithoutBase,
    /// The filename has no usable component (for example `\\server` alone).
    BadPath,
    /// A path component is not a valid name (too long, for example).
    Name(NameError),
}

/// A skipped row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkippedRow {
    /// 1-based line where the row starts.
    pub line: usize,
    /// Why it was skipped.
    pub reason: SkipReason,
}

/// What [`read_efu`] found besides the entries.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EfuReport {
    /// Data rows read (blank lines excluded).
    pub rows: usize,
    /// Rows naming a path an earlier row already named; the last one wins.
    pub duplicate_rows: usize,
    /// Rows skipped.
    pub skipped_rows: usize,
    /// The first 100 skipped rows.
    pub first_skipped: Vec<SkippedRow>,
    /// Folders created for paths no row names.
    pub reconstructed_folders: usize,
    /// Header columns that were not used, as written.
    pub ignored_columns: Vec<String>,
    /// The builder's report (orphans are entries below a path a row named as
    /// a file).
    pub build: BuildReport,
}

/// Why an EFU file could not be read at all.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EfuError {
    /// The file has no header line.
    MissingHeader,
    /// The header has no `Filename` column.
    MissingFilenameColumn,
    /// `base_dir` is not an absolute path.
    BadBaseDir,
    /// The store would be too large.
    Store(StoreError),
}

impl fmt::Display for EfuError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingHeader => write!(f, "the EFU file has no header line"),
            Self::MissingFilenameColumn => write!(f, "the EFU header has no Filename column"),
            Self::BadBaseDir => write!(f, "the base folder is not an absolute path"),
            Self::Store(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for EfuError {}

impl From<StoreError> for EfuError {
    fn from(e: StoreError) -> Self {
        Self::Store(e)
    }
}

#[derive(Default)]
struct Columns {
    filename: Option<usize>,
    size: Option<usize>,
    date_modified: Option<usize>,
    date_created: Option<usize>,
    date_accessed: Option<usize>,
    attributes: Option<usize>,
}

/// Key used as the "parent" of volume roots in the lookup map.
const ROOT_PARENT: u64 = u64::MAX;

/// FxHash-style hasher for keys that are already hashes.
#[derive(Default)]
struct WordHasher(u64);

impl Hasher for WordHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u64(u64::from(b));
        }
    }
    fn write_u64(&mut self, n: u64) {
        self.0 = (self.0.rotate_left(5) ^ n).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
}

type FastMap<K, V> = HashMap<K, V, BuildHasherDefault<WordHasher>>;

/// Maps (parent key, folded name) to entry keys while reading.
struct Resolver {
    /// By (parent key, hash of the folded name).
    by_hash: FastMap<(u64, u64), u64>,
    /// Names whose hash collided with a different name under the same parent.
    by_name: HashMap<(u64, Vec<u8>), u64>,
    /// Builder sequence number of each key's first entry.
    first_seq: Vec<usize>,
    /// Whether a row (not only a path below it) named the key.
    named: Vec<bool>,
    fold: Vec<u8>,
    other_fold: Vec<u8>,
}

/// Case-insensitive form used to match path components (Windows paths are
/// case-insensitive): simple lowercase mapping.
fn fold_into(name: &[u8], out: &mut Vec<u8>) {
    out.clear();
    match std::str::from_utf8(name) {
        Ok(s) if !s.is_ascii() => {
            for c in s.chars().flat_map(char::to_lowercase) {
                let mut tmp = [0u8; 4];
                out.extend_from_slice(c.encode_utf8(&mut tmp).as_bytes());
            }
        }
        _ => out.extend(name.iter().map(u8::to_ascii_lowercase)),
    }
}

fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

impl Resolver {
    fn new(capacity: usize) -> Self {
        Self {
            by_hash: FastMap::with_capacity_and_hasher(capacity, BuildHasherDefault::default()),
            by_name: HashMap::new(),
            first_seq: Vec::new(),
            named: Vec::new(),
            fold: Vec::new(),
            other_fold: Vec::new(),
        }
    }

    fn lookup(&mut self, builder: &StoreBuilder, parent: u64, name: &str) -> Option<u64> {
        fold_into(name.as_bytes(), &mut self.fold);
        let h = fnv1a(&self.fold);
        let key = *self.by_hash.get(&(parent, h))?;
        fold_into(
            builder.added_name(self.first_seq[key as usize]).as_bytes(),
            &mut self.other_fold,
        );
        if self.other_fold == self.fold {
            Some(key)
        } else {
            self.by_name.get(&(parent, self.fold.clone())).copied()
        }
    }

    /// Registers a new key for `name` under `parent`; `lookup` must have just
    /// been called with the same arguments (it leaves the folded name behind).
    fn register(&mut self, builder: &StoreBuilder, parent: u64) -> u64 {
        let key = self.first_seq.len() as u64;
        self.first_seq.push(builder.len());
        self.named.push(false);
        let h = fnv1a(&self.fold);
        match self.by_hash.entry((parent, h)) {
            std::collections::hash_map::Entry::Occupied(_) => {
                self.by_name.insert((parent, self.fold.clone()), key);
            }
            std::collections::hash_map::Entry::Vacant(slot) => {
                slot.insert(key);
            }
        }
        key
    }
}

fn is_sep(c: char) -> bool {
    c == '\\' || c == '/'
}

/// Splits a filename into path components, root first (`C:` or
/// `\\server\share`), resolving `.` and `..` (never above the root).
fn parse_path<'a>(
    raw: &'a str,
    base: Option<&[String]>,
    out: &mut Vec<Cow<'a, str>>,
) -> Result<(), SkipReason> {
    out.clear();
    let b = raw.as_bytes();
    let rest: &str = if b.len() >= 2 && is_sep(b[0] as char) && is_sep(b[1] as char) {
        // UNC: the root is `\\server\share`.
        let mut i = 2;
        let mut next_part = || {
            while i < b.len() && is_sep(b[i] as char) {
                i += 1;
            }
            let start = i;
            while i < b.len() && !is_sep(b[i] as char) {
                i += 1;
            }
            (start < i).then(|| &raw[start..i])
        };
        let (Some(server), Some(share)) = (next_part(), next_part()) else {
            return Err(SkipReason::BadPath);
        };
        out.push(Cow::Owned(format!("\\\\{server}\\{share}")));
        &raw[i..]
    } else if b.len() >= 2 && b[1] == b':' && b[0].is_ascii_alphabetic() {
        out.push(Cow::Borrowed(&raw[..2]));
        &raw[2..]
    } else if b.first().is_some_and(|&c| is_sep(c as char)) {
        let base = base.ok_or(SkipReason::RelativeWithoutBase)?;
        out.push(Cow::Owned(base[0].clone()));
        &raw[1..]
    } else {
        let base = base.ok_or(SkipReason::RelativeWithoutBase)?;
        out.extend(base.iter().map(|c| Cow::Owned(c.clone())));
        raw
    };
    for comp in rest.split(is_sep) {
        match comp {
            "" | "." => {}
            ".." => {
                if out.len() > 1 {
                    out.pop();
                }
            }
            c => out.push(Cow::Borrowed(c)),
        }
    }
    if out.is_empty() {
        return Err(SkipReason::BadPath);
    }
    Ok(())
}

fn parse_u64(cell: &[u8]) -> Option<u64> {
    std::str::from_utf8(cell).ok()?.trim().parse().ok()
}

fn parse_attributes(cell: &[u8]) -> Option<u32> {
    let s = std::str::from_utf8(cell).ok()?.trim();
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u32::from_str_radix(hex, 16).ok()
    } else {
        s.parse().ok()
    }
}

/// Reads an EFU file (UTF-8, optional BOM) into a store.
///
/// The header line is required and must have a `Filename` column; `Size`,
/// `Date Modified`, `Date Created`, `Date Accessed` and `Attributes` are used
/// when present (names compared case-insensitively; a repeated column: the last
/// one is used); other columns are ignored and listed in the report. A row is
/// a folder when its filename ends with `\` or `/` or its attributes include
/// `FILE_ATTRIBUTE_DIRECTORY`. Missing parent folders are created as
/// reconstructed folders. A path named twice: the last row wins. Sizes given
/// for folders are ignored: folder sizes are computed from the files.
pub fn read_efu(data: &[u8], options: &EfuReadOptions) -> Result<(Store, EfuReport), EfuError> {
    let base: Option<Vec<String>> = match &options.base_dir {
        None => None,
        Some(dir) => {
            let mut comps = Vec::new();
            parse_path(dir, None, &mut comps).map_err(|_| EfuError::BadBaseDir)?;
            Some(comps.into_iter().map(Cow::into_owned).collect())
        }
    };

    let mut csv = CsvReader::new(data);
    let (mut buf, mut ends) = (Vec::new(), Vec::new());
    let mut report = EfuReport::default();
    csv.next_record(&mut buf, &mut ends)
        .ok_or(EfuError::MissingHeader)?;
    let mut cols = Columns::default();
    for i in 0..ends.len() {
        let name = String::from_utf8_lossy(field(&buf, &ends, i).unwrap_or_default());
        let slot = match name.trim().to_ascii_lowercase().as_str() {
            "filename" => &mut cols.filename,
            "size" => &mut cols.size,
            "date modified" => &mut cols.date_modified,
            "date created" => &mut cols.date_created,
            "date accessed" => &mut cols.date_accessed,
            "attributes" => &mut cols.attributes,
            _ => {
                report.ignored_columns.push(name.into_owned());
                continue;
            }
        };
        *slot = Some(i);
    }
    let filename_col = cols.filename.ok_or(EfuError::MissingFilenameColumn)?;

    let mut builder = StoreBuilder::with_capacity(options.columns, data.len() / 80);
    let mut resolver = Resolver::new(data.len() / 100);
    // Parent of the previous row, by its raw folder text.
    let mut cached_prefix = String::new();
    let mut cached_parent: Option<u64> = None;

    while let Some(line) = csv.next_record(&mut buf, &mut ends) {
        let cell = |c: Option<usize>| c.and_then(|i| field(&buf, &ends, i)).unwrap_or_default();
        let raw_bytes = cell(Some(filename_col));
        if raw_bytes.is_empty() {
            if ends.len() == 1 {
                continue; // blank line
            }
            report.rows += 1;
            skip(&mut report, line, SkipReason::EmptyFilename);
            continue;
        }
        report.rows += 1;
        let attributes = parse_attributes(cell(cols.attributes)).unwrap_or(UNKNOWN_ATTRIBUTES);
        let meta = Meta {
            size: parse_u64(cell(cols.size)).unwrap_or(UNKNOWN_U64),
            date_modified: parse_date(cell(cols.date_modified)).unwrap_or(UNKNOWN_U64),
            date_created: parse_date(cell(cols.date_created)).unwrap_or(UNKNOWN_U64),
            date_accessed: parse_date(cell(cols.date_accessed)).unwrap_or(UNKNOWN_U64),
            attributes,
        };
        let raw: Cow<'_, str> = String::from_utf8_lossy(raw_bytes);
        let trailing_sep = raw.ends_with(is_sep);
        let is_folder = trailing_sep
            || (attributes != UNKNOWN_ATTRIBUTES && attributes & ATTRIBUTE_DIRECTORY != 0);
        let trimmed = raw.trim_end_matches(is_sep);

        // Fast path: same folder text as the previous row.
        let split = trimmed.rfind(is_sep);
        let fast = split.and_then(|pos| {
            let (prefix, last) = (&trimmed[..pos], &trimmed[pos + 1..]);
            (cached_parent.is_some() && prefix == cached_prefix && !matches!(last, "" | "." | ".."))
                .then_some((cached_parent?, last))
        });
        let (parent, last): (Option<u64>, Cow<'_, str>) = if let Some((p, last)) = fast {
            (Some(p), Cow::Borrowed(last))
        } else {
            let mut comps: Vec<Cow<'_, str>> = Vec::new();
            if let Err(reason) = parse_path(trimmed, base.as_deref(), &mut comps) {
                skip(&mut report, line, reason);
                continue;
            }
            if let Some(err) = comps.iter().find_map(|c| Name::new(c).err()) {
                skip(&mut report, line, SkipReason::Name(err));
                continue;
            }
            let mut parent = ROOT_PARENT;
            for (depth, comp) in comps[..comps.len() - 1].iter().enumerate() {
                parent = match resolver.lookup(&builder, parent, comp) {
                    Some(k) => k,
                    None => {
                        let key = resolver.register(&builder, parent);
                        builder.add(BuildEntry {
                            key,
                            parent: (depth > 0).then_some(parent),
                            name: Name::new(comp)
                                .unwrap_or_else(|_| unreachable!("components are validated above")),
                            kind: Kind::Folder,
                            meta: Meta::UNKNOWN,
                            reconstructed: true,
                        })?;
                        key
                    }
                };
            }
            let parent = (comps.len() > 1).then_some(parent);
            match (split, parent) {
                (Some(pos), Some(p)) if !matches!(&trimmed[pos + 1..], "" | "." | "..") => {
                    cached_prefix.clear();
                    cached_prefix.push_str(&trimmed[..pos]);
                    cached_parent = Some(p);
                }
                _ => cached_parent = None,
            }
            let last = comps.pop().unwrap_or_default();
            (parent, last)
        };
        let name = match Name::new(&last) {
            Ok(n) => n,
            Err(e) => {
                skip(&mut report, line, SkipReason::Name(e));
                continue;
            }
        };
        let lookup_parent = parent.unwrap_or(ROOT_PARENT);
        let key = match resolver.lookup(&builder, lookup_parent, &last) {
            Some(k) => {
                if resolver.named[k as usize] {
                    report.duplicate_rows += 1;
                }
                k
            }
            None => resolver.register(&builder, lookup_parent),
        };
        resolver.named[key as usize] = true;
        builder.add(BuildEntry {
            key,
            parent,
            name,
            kind: if is_folder || parent.is_none() {
                Kind::Folder
            } else {
                Kind::File
            },
            meta,
            reconstructed: false,
        })?;
    }

    let (store, build) = builder.build();
    report.reconstructed_folders = store
        .flags_column()
        .iter()
        .filter(|&&f| f & flags::RECONSTRUCTED != 0)
        .count();
    report.build = build;
    Ok((store, report))
}

fn skip(report: &mut EfuReport, line: usize, reason: SkipReason) {
    report.skipped_rows += 1;
    if report.first_skipped.len() < 100 {
        report.first_skipped.push(SkippedRow { line, reason });
    }
}

/// Reads an EFU file from disk. Unless `options.base_dir` is set, relative
/// filenames resolve against the file's folder.
pub fn read_efu_file(
    path: &std::path::Path,
    options: &EfuReadOptions,
) -> std::io::Result<Result<(Store, EfuReport), EfuError>> {
    let data = std::fs::read(path)?;
    let mut options = options.clone();
    if options.base_dir.is_none() {
        let dir = std::path::absolute(path)?
            .parent()
            .map(|p| p.to_string_lossy().into_owned());
        options.base_dir = dir;
    }
    Ok(read_efu(&data, &options))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn comps(raw: &str, base: Option<&[String]>) -> Result<Vec<String>, SkipReason> {
        let mut out = Vec::new();
        parse_path(raw, base, &mut out)?;
        Ok(out.into_iter().map(Cow::into_owned).collect())
    }

    #[test]
    fn path_forms() {
        let base: Vec<String> = vec!["D:".into(), "Lists".into()];
        assert_eq!(comps("C:\\a\\b", None).unwrap(), ["C:", "a", "b"]);
        assert_eq!(comps("C:/a/./b/../c", None).unwrap(), ["C:", "a", "c"]);
        assert_eq!(comps("C:\\..\\..\\a", None).unwrap(), ["C:", "a"]);
        assert_eq!(comps("C:", None).unwrap(), ["C:"]);
        assert_eq!(
            comps("\\\\server\\share\\dir\\f.txt", None).unwrap(),
            ["\\\\server\\share", "dir", "f.txt"]
        );
        assert_eq!(comps("\\\\server", None), Err(SkipReason::BadPath));
        assert_eq!(comps("x.txt", None), Err(SkipReason::RelativeWithoutBase));
        assert_eq!(comps("\\x.txt", None), Err(SkipReason::RelativeWithoutBase));
        assert_eq!(
            comps("x.txt", Some(&base)).unwrap(),
            ["D:", "Lists", "x.txt"]
        );
        assert_eq!(
            comps("sub\\x.txt", Some(&base)).unwrap(),
            ["D:", "Lists", "sub", "x.txt"]
        );
        assert_eq!(comps("..\\x.txt", Some(&base)).unwrap(), ["D:", "x.txt"]);
        assert_eq!(comps("\\x.txt", Some(&base)).unwrap(), ["D:", "x.txt"]);
    }

    #[test]
    fn attribute_and_number_cells() {
        assert_eq!(parse_attributes(b"32"), Some(32));
        assert_eq!(parse_attributes(b"0x10"), Some(16));
        assert_eq!(parse_attributes(b"0X2F"), Some(0x2F));
        assert_eq!(parse_attributes(b""), None);
        assert_eq!(parse_attributes(b"zz"), None);
        assert_eq!(parse_u64(b" 1024 "), Some(1024));
        assert_eq!(parse_u64(b"-1"), None);
    }
}
