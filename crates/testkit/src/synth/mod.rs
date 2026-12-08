//! Deterministic synthetic file trees.
//!
//! A [`SynthSpec`] (generator version, seed, entry count) always produces the
//! same [`SynthTree`], on every platform and forever:
//!
//! - the PRNG is an in-house SplitMix64, not a dependency;
//! - only integer arithmetic is used (no `f64::exp` or `ln`, whose last bits
//!   differ between C runtimes);
//! - nothing depends on hash-map iteration order (maps are only probed);
//! - duplicate names per folder are removed with an ASCII-only case fold, which
//!   does not depend on the Unicode tables of the Rust version.
//!
//! Any change to the output must bump [`GENERATOR_VERSION`] and the hash pinned
//! by the `synth_efu_hash_is_pinned` test, deliberately. M3.2 loads the EFU
//! output into the reference Everything to produce golden results, so the
//! output format is the one Everything's own tools write (see
//! [`SynthTree::write_efu`]).
//!
//! What a tree looks like:
//!
//! - two volume roots, `C:` and `D:` (one, `C:`, below 100 entries);
//! - 12% folders, about 4% of them empty; depth mostly 3 to 12 with a long
//!   tail (some paths pass 260 characters); some folders hold far more
//!   entries than others;
//! - names from a realistic mix: an extension table, common repeated names
//!   (`index.js`, `README.md`, `desktop.ini`), numbers, dotfiles, names
//!   without an extension, multiple dots, spaces, punctuation, mixed case,
//!   about 2.5% non-ASCII names (accented Latin, Greek, Cyrillic, CJK, emoji,
//!   combining marks) and a few names of exactly 255 UTF-16 units;
//! - log-normal file sizes (median about 10 KB) with 2% empty files and some
//!   of 1 to 16 GiB; dates spread over 2004 to 2025; hidden and system
//!   attributes.

mod rng;
mod words;

pub use rng::SplitMix64;

use std::collections::HashSet;
use std::fmt;
use std::hash::{BuildHasherDefault, Hasher};
use std::io::{self, Write};
use words::*;

/// Version of the generation algorithm. Bump it with any change to the output.
pub const GENERATOR_VERSION: u32 = 1;

const NO_PARENT: u32 = u32::MAX;
const MAX_DEPTH: usize = 64;
const MAX_UNITS: usize = 255;

const FILE_ATTRIBUTE_READONLY: u32 = 0x1;
const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
const FILE_ATTRIBUTE_SYSTEM: u32 = 0x4;
const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
const FILE_ATTRIBUTE_ARCHIVE: u32 = 0x20;
const FILE_ATTRIBUTE_NORMAL: u32 = 0x80;

/// FILETIME of 2004-01-01T00:00:00Z.
const DATE_START: u64 = 127_173_888_000_000_000;
/// FILETIME of 2026-01-01T00:00:00Z.
const DATE_END: u64 = 134_116_992_000_000_000;
const TICKS_PER_DAY: u64 = 864_000_000_000;

/// What to generate.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SynthSpec {
    /// Generator version; must equal [`GENERATOR_VERSION`].
    pub version: u32,
    /// PRNG seed.
    pub seed: u64,
    /// Total entries, roots included.
    pub entries: usize,
}

impl SynthSpec {
    /// Seed of the presets ("GF_SYNTH" in ASCII).
    pub const DEFAULT_SEED: u64 = 0x4746_5F53_594E_5448;

    /// A spec with the current version and the default seed.
    pub const fn new(entries: usize) -> Self {
        Self {
            version: GENERATOR_VERSION,
            seed: Self::DEFAULT_SEED,
            entries,
        }
    }

    /// 2 000 entries, for unit tests.
    pub const SMALL: Self = Self::new(2_000);
    /// 1 000 000 entries.
    pub const ONE_MILLION: Self = Self::new(1_000_000);
    /// 5 000 000 entries.
    pub const FIVE_MILLION: Self = Self::new(5_000_000);

    /// Generates the tree.
    pub fn generate(&self) -> Result<SynthTree, SynthError> {
        if self.version != GENERATOR_VERSION {
            return Err(SynthError::UnsupportedVersion(self.version));
        }
        if self.entries == 0 || self.entries >= NO_PARENT as usize {
            return Err(SynthError::BadEntryCount(self.entries));
        }
        Ok(generate(self))
    }
}

/// Why a spec cannot be generated.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SynthError {
    /// The spec names a generator version this build does not implement.
    UnsupportedVersion(u32),
    /// Zero entries, or more than a store can hold.
    BadEntryCount(usize),
}

impl fmt::Display for SynthError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedVersion(v) => write!(
                f,
                "generator version {v} is not available (this build has {GENERATOR_VERSION})"
            ),
            Self::BadEntryCount(n) => write!(f, "cannot generate {n} entries"),
        }
    }
}

impl std::error::Error for SynthError {}

/// One generated entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SynthEntry<'a> {
    /// Key: the entry's index in the tree.
    pub key: u64,
    /// The parent's key; `None` for volume roots.
    pub parent: Option<u64>,
    /// The name (always valid UTF-8, at most 255 UTF-16 units).
    pub name: &'a str,
    /// True for folders.
    pub is_folder: bool,
    /// File size in bytes; `None` for folders.
    pub size: Option<u64>,
    /// Date modified (FILETIME).
    pub date_modified: u64,
    /// Date created (FILETIME).
    pub date_created: u64,
    /// Windows attributes (folders include `FILE_ATTRIBUTE_DIRECTORY`).
    pub attributes: u32,
}

/// A generated tree, in parent-first breadth-first order: roots first, every
/// parent before its children, each folder's children adjacent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SynthTree {
    spec: SynthSpec,
    parents: Vec<u32>,
    is_folder: Vec<bool>,
    names: String,
    name_ends: Vec<u32>,
    sizes: Vec<u64>,
    date_modified: Vec<u64>,
    date_created: Vec<u64>,
    attributes: Vec<u32>,
}

/// Shape statistics of a tree, for tests and reports.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SynthStats {
    /// Entries.
    pub entries: usize,
    /// Folders (roots included).
    pub folders: usize,
    /// Folders without children.
    pub empty_folders: usize,
    /// Average name length in bytes.
    pub average_name_bytes: f64,
    /// Average depth (roots are 0).
    pub average_depth: f64,
    /// Deepest entry.
    pub max_depth: usize,
    /// Share of entries with depth 3 to 12.
    pub depth_3_to_12: f64,
    /// Full paths longer than 260 characters (UTF-16 units).
    pub paths_over_260: usize,
    /// Names with a non-ASCII character.
    pub non_ascii_names: usize,
    /// Names of exactly 255 UTF-16 units.
    pub names_at_limit: usize,
    /// Files of 0 bytes.
    pub empty_files: usize,
    /// Files of 1 GiB or more.
    pub huge_files: usize,
    /// Most children of one folder.
    pub max_children: usize,
}

impl SynthTree {
    /// The spec this tree was generated from.
    pub fn spec(&self) -> SynthSpec {
        self.spec
    }

    /// Number of entries.
    pub fn len(&self) -> usize {
        self.parents.len()
    }

    /// True for an empty tree (never produced by `generate`).
    pub fn is_empty(&self) -> bool {
        self.parents.is_empty()
    }

    /// Entry `i`.
    pub fn entry(&self, i: usize) -> SynthEntry<'_> {
        let p = self.parents[i];
        SynthEntry {
            key: i as u64,
            parent: (p != NO_PARENT).then_some(u64::from(p)),
            name: self.name(i),
            is_folder: self.is_folder[i],
            size: (!self.is_folder[i]).then_some(self.sizes[i]),
            date_modified: self.date_modified[i],
            date_created: self.date_created[i],
            attributes: self.attributes[i],
        }
    }

    /// All entries in order.
    pub fn iter(&self) -> impl Iterator<Item = SynthEntry<'_>> + '_ {
        (0..self.len()).map(|i| self.entry(i))
    }

    fn name(&self, i: usize) -> &str {
        let start = if i == 0 {
            0
        } else {
            self.name_ends[i - 1] as usize
        };
        &self.names[start..self.name_ends[i] as usize]
    }

    /// Full path in Everything's form (`C:\Users\a.txt`; a root is `C:`).
    pub fn full_path(&self, i: usize) -> String {
        let mut chain = vec![i];
        let mut p = self.parents[i];
        while p != NO_PARENT {
            chain.push(p as usize);
            p = self.parents[p as usize];
        }
        chain
            .iter()
            .rev()
            .map(|&e| self.name(e))
            .collect::<Vec<_>>()
            .join("\\")
    }

    /// Writes the tree as an EFU file list, byte for byte what Glass Finder's
    /// `efu::write_efu` writes for the same entries with size, date modified,
    /// date created and attributes indexed. That is the format of voidtools'
    /// `es.exe -export-efu`: UTF-8 without BOM, CRLF, header
    /// `Filename,Size,Date Modified,Date Created,Attributes`, full paths always
    /// quoted with a trailing `\` on folders, raw FILETIMEs, decimal
    /// attributes, folder sizes left empty.
    pub fn write_efu<W: Write>(&self, out: W) -> io::Result<()> {
        let mut w = io::BufWriter::with_capacity(1 << 20, out);
        w.write_all(b"Filename,Size,Date Modified,Date Created,Attributes\r\n")?;
        // Full paths of folders, built once (parents come first).
        let mut folder_paths: Vec<u8> = Vec::new();
        let mut folder_span = vec![(0usize, 0usize); self.len()];
        let mut line = Vec::with_capacity(512);
        for i in 0..self.len() {
            line.clear();
            line.push(b'"');
            let path_start = line.len();
            let p = self.parents[i];
            if p != NO_PARENT {
                let (s, l) = folder_span[p as usize];
                // Already escaped when it was stored.
                line.extend_from_slice(&folder_paths[s..s + l]);
                line.push(b'\\');
            }
            push_quoted(&mut line, self.name(i).as_bytes());
            if self.is_folder[i] {
                let start = folder_paths.len();
                folder_paths.extend_from_slice(&line[path_start..]);
                folder_span[i] = (start, folder_paths.len() - start);
                line.push(b'\\');
            }
            line.extend_from_slice(b"\",");
            if !self.is_folder[i] {
                push_u64(&mut line, self.sizes[i]);
            }
            line.push(b',');
            push_u64(&mut line, self.date_modified[i]);
            line.push(b',');
            push_u64(&mut line, self.date_created[i]);
            line.push(b',');
            push_u64(&mut line, u64::from(self.attributes[i]));
            line.extend_from_slice(b"\r\n");
            w.write_all(&line)?;
        }
        w.flush()
    }

    /// The EFU output in memory.
    pub fn efu_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.len() * 100);
        self.write_efu(&mut out)
            .expect("writing to a Vec cannot fail");
        out
    }

    /// FNV-1a 64 of the EFU output, computed without holding it in memory.
    pub fn efu_hash(&self) -> u64 {
        let mut h = Fnv1aWriter(FNV_OFFSET);
        self.write_efu(&mut h).expect("hashing cannot fail");
        h.0
    }

    /// Shape statistics.
    pub fn stats(&self) -> SynthStats {
        let n = self.len();
        let mut depth = vec![0usize; n];
        let mut path_units = vec![0usize; n];
        let mut children = vec![0usize; n];
        let mut s = SynthStats {
            entries: n,
            ..SynthStats::default()
        };
        let (mut name_bytes, mut depth_sum, mut mid) = (0usize, 0usize, 0usize);
        for i in 0..n {
            let name = self.name(i);
            let units = name.encode_utf16().count();
            name_bytes += name.len();
            let p = self.parents[i];
            if p != NO_PARENT {
                let p = p as usize;
                depth[i] = depth[p] + 1;
                path_units[i] = path_units[p] + 1 + units;
                children[p] += 1;
            } else {
                path_units[i] = units;
            }
            depth_sum += depth[i];
            s.max_depth = s.max_depth.max(depth[i]);
            mid += usize::from((3..=12).contains(&depth[i]));
            s.paths_over_260 += usize::from(path_units[i] > 260);
            s.non_ascii_names += usize::from(!name.is_ascii());
            s.names_at_limit += usize::from(units == MAX_UNITS);
            if self.is_folder[i] {
                s.folders += 1;
            } else {
                s.empty_files += usize::from(self.sizes[i] == 0);
                s.huge_files += usize::from(self.sizes[i] >= 1 << 30);
            }
        }
        for i in 0..n {
            s.empty_folders += usize::from(self.is_folder[i] && children[i] == 0);
        }
        s.max_children = children.iter().copied().max().unwrap_or(0);
        s.average_name_bytes = name_bytes as f64 / n as f64;
        s.average_depth = depth_sum as f64 / n as f64;
        s.depth_3_to_12 = mid as f64 / n as f64;
        s
    }
}

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;

struct Fnv1aWriter(u64);

impl Write for Fnv1aWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let mut h = self.0;
        for &b in buf {
            h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        }
        self.0 = h;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn push_quoted(out: &mut Vec<u8>, text: &[u8]) {
    for &b in text {
        if b == b'"' {
            out.push(b'"');
        }
        out.push(b);
    }
}

fn push_u64(out: &mut Vec<u8>, mut v: u64) {
    let mut tmp = [0u8; 20];
    let mut i = tmp.len();
    loop {
        i -= 1;
        tmp[i] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    out.extend_from_slice(&tmp[i..]);
}

/// Hasher for keys that are already well-mixed 64-bit hashes.
#[derive(Default)]
struct PreHashed(u64);

impl Hasher for PreHashed {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0.rotate_left(8) ^ u64::from(b)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        }
    }
    fn write_u64(&mut self, n: u64) {
        self.0 = n;
    }
}

// ----- generation ------------------------------------------------------------

/// Folder depth distribution: depths 1 to 12 by weight (97%), then a
/// geometric tail up to `MAX_DEPTH`.
const DEPTH_WEIGHTS: [u64; 12] = [2, 5, 9, 12, 13, 13, 12, 10, 8, 6, 4, 3];

fn sample_depth(rng: &mut SplitMix64) -> usize {
    let mut r = rng.below(100);
    for (i, &w) in DEPTH_WEIGHTS.iter().enumerate() {
        if r < w {
            return i + 1;
        }
        r -= w;
    }
    let mut d = 13;
    while d < MAX_DEPTH && rng.below(5) != 0 {
        d += 1;
    }
    d
}

/// Picks a parent: 70% uniform, 30% strongly skewed towards the first folders
/// of the level, so some folders get many entries.
fn pick(rng: &mut SplitMix64, list: &[u32]) -> u32 {
    let idx = if rng.below(10) < 3 {
        let u = rng.next_u64() >> 32;
        let u3 = (((u * u) >> 32) * u) >> 32;
        ((u3 * list.len() as u64) >> 32) as usize
    } else {
        rng.index(list.len())
    };
    list[idx]
}

fn generate(spec: &SynthSpec) -> SynthTree {
    let mut rng = SplitMix64::new(spec.seed);
    let n = spec.entries;
    let root_names: &[&str] = if n >= 100 { &["C:", "D:"] } else { &["C:"] };
    let roots = root_names.len().min(n);
    let n_folders = (n * 12 / 100).max(roots);
    let n_files = n - n_folders;

    // 1. Structure, in generation order.
    let mut gen_parent: Vec<u32> = Vec::with_capacity(n);
    let mut gen_folder: Vec<bool> = Vec::with_capacity(n);
    let mut levels: Vec<Vec<u32>> = vec![Vec::new(); MAX_DEPTH + 2];
    for i in 0..roots {
        gen_parent.push(NO_PARENT);
        gen_folder.push(true);
        levels[0].push(i as u32);
    }
    let mut per_depth = [0usize; MAX_DEPTH + 1];
    for _ in roots..n_folders {
        per_depth[sample_depth(&mut rng)] += 1;
    }
    for (d, &count) in per_depth.iter().enumerate().skip(1) {
        for _ in 0..count {
            let level = (0..d).rev().find(|&l| !levels[l].is_empty()).unwrap_or(0);
            let parent = pick(&mut rng, &levels[level]);
            let id = gen_parent.len() as u32;
            gen_parent.push(parent);
            gen_folder.push(true);
            // About 4% of folders stay empty.
            if !rng.chance(400) {
                levels[level + 1].push(id);
            }
        }
    }
    for _ in 0..n_files {
        let want = if rng.chance(100) {
            0
        } else {
            sample_depth(&mut rng)
        };
        let level = (0..=want)
            .rev()
            .find(|&l| !levels[l].is_empty())
            .unwrap_or(0);
        gen_parent.push(pick(&mut rng, &levels[level]));
        gen_folder.push(false);
    }
    drop(levels);

    // 2. Parent-first breadth-first order (children keep generation order).
    let mut start = vec![0u32; n + 1];
    for &p in &gen_parent {
        if p != NO_PARENT {
            start[p as usize + 1] += 1;
        }
    }
    for i in 0..n {
        start[i + 1] += start[i];
    }
    let mut fill = start.clone();
    let mut child_list = vec![0u32; start[n] as usize];
    for (i, &p) in gen_parent.iter().enumerate() {
        if p != NO_PARENT {
            child_list[fill[p as usize] as usize] = i as u32;
            fill[p as usize] += 1;
        }
    }
    drop(fill);
    let mut order: Vec<u32> = (0..roots as u32).collect();
    order.reserve(n - roots);
    let mut k = 0;
    while k < order.len() {
        let p = order[k] as usize;
        order.extend_from_slice(&child_list[start[p] as usize..start[p + 1] as usize]);
        k += 1;
    }
    drop(child_list);
    drop(start);
    let mut new_index = vec![0u32; n];
    for (new, &old) in order.iter().enumerate() {
        new_index[old as usize] = new as u32;
    }

    // 3. Names and metadata, in final order.
    let mut tree = SynthTree {
        spec: *spec,
        parents: Vec::with_capacity(n),
        is_folder: Vec::with_capacity(n),
        names: String::with_capacity(n * 20),
        name_ends: Vec::with_capacity(n),
        sizes: Vec::with_capacity(n),
        date_modified: Vec::with_capacity(n),
        date_created: Vec::with_capacity(n),
        attributes: Vec::with_capacity(n),
    };
    let mut seen: HashSet<u64, BuildHasherDefault<PreHashed>> =
        HashSet::with_capacity_and_hasher(n, BuildHasherDefault::default());
    let mut buf = String::new();
    let mut alt = String::new();
    for (i, &old) in order.iter().enumerate() {
        let old = old as usize;
        let parent = match gen_parent[old] {
            NO_PARENT => NO_PARENT,
            p => new_index[p as usize],
        };
        let folder = gen_folder[old];
        if parent == NO_PARENT {
            buf.clear();
            buf.push_str(root_names[i]);
        } else if folder {
            folder_name(&mut rng, &mut buf);
        } else {
            file_name(&mut rng, &mut buf);
        }
        // Unique per folder, case-insensitively.
        if !seen.insert(name_key(parent, &buf)) {
            let mut k = 2;
            loop {
                with_suffix(&buf, folder, k, &mut alt);
                if seen.insert(name_key(parent, &alt)) {
                    break;
                }
                k += 1;
            }
            std::mem::swap(&mut buf, &mut alt);
        }
        tree.names.push_str(&buf);
        tree.name_ends.push(tree.names.len() as u32);
        tree.parents.push(parent);
        tree.is_folder.push(folder);
        let (modified, created) = dates(&mut rng);
        tree.date_modified.push(modified);
        tree.date_created.push(created);
        if folder {
            tree.sizes.push(0);
            tree.attributes.push(folder_attributes(&mut rng, &buf));
        } else {
            tree.sizes.push(file_size(&mut rng));
            tree.attributes.push(file_attributes(&mut rng, &buf));
        }
    }
    tree
}

/// Hash of (parent, ASCII-lowercased name).
fn name_key(parent: u32, name: &str) -> u64 {
    let mut h = FNV_OFFSET;
    for b in parent.to_le_bytes() {
        h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
    }
    for b in name.bytes() {
        h = (h ^ u64::from(b.to_ascii_lowercase())).wrapping_mul(0x0100_0000_01b3);
    }
    // Final mix, so the set's buckets spread well.
    h ^= h >> 33;
    h = h.wrapping_mul(0xff51_afd7_ed55_8ccd);
    h ^ (h >> 33)
}

/// `name (k).ext`, trimming the stem so the result stays within 255 units.
fn with_suffix(base: &str, folder: bool, k: u32, out: &mut String) {
    let (stem, ext) = match base.rfind('.') {
        Some(dot) if !folder && dot > 0 => base.split_at(dot),
        _ => (base, ""),
    };
    let suffix = format!(" ({k})");
    let budget = MAX_UNITS - ext.encode_utf16().count() - suffix.len();
    out.clear();
    let mut units = 0;
    for c in stem.chars() {
        if units + c.len_utf16() > budget {
            break;
        }
        out.push(c);
        units += c.len_utf16();
    }
    out.push_str(&suffix);
    out.push_str(ext);
}

fn units(s: &str) -> usize {
    s.encode_utf16().count()
}

/// Removes trailing spaces and dots (Windows strips them) and never leaves
/// the name empty.
fn sanitize_end(buf: &mut String) {
    while buf.ends_with(' ') || buf.ends_with('.') {
        buf.pop();
    }
    if buf.is_empty() {
        buf.push('x');
    }
}

fn pick_str<'a>(rng: &mut SplitMix64, list: &[&'a str]) -> &'a str {
    list[rng.index(list.len())]
}

fn push_word(rng: &mut SplitMix64, buf: &mut String, style: u64, first: bool) {
    let w = pick_str(rng, WORDS);
    match style {
        // lower case
        0..45 => buf.push_str(w),
        // Title Case
        45..75 => push_title(buf, w),
        // UPPER CASE
        75..80 => buf.push_str(&w.to_ascii_uppercase()),
        // camelCase
        _ => {
            if first {
                buf.push_str(w);
            } else {
                push_title(buf, w);
            }
        }
    }
}

fn push_title(buf: &mut String, w: &str) {
    let mut chars = w.chars();
    if let Some(c) = chars.next() {
        buf.push(c.to_ascii_uppercase());
        buf.push_str(chars.as_str());
    }
}

/// Words with a shared separator and case style.
fn push_words(rng: &mut SplitMix64, buf: &mut String, max_words: u64) {
    // File stems: 1 to 3 words, a quarter of them one word longer.
    let count = 1 + rng.below(max_words) + u64::from(max_words >= 3 && rng.below(4) == 0);
    let style = rng.below(100);
    let sep = match rng.below(100) {
        0..25 => "_",
        25..45 => "-",
        45..70 => " ",
        70..85 => "",
        _ => ".",
    };
    // Words glued without a separator are camel-cased so they stay readable.
    let style = if sep.is_empty() && style < 45 {
        90
    } else {
        style
    };
    for k in 0..count {
        if k > 0 {
            buf.push_str(sep);
        }
        push_word(rng, buf, style, k == 0);
    }
}

fn push_number(rng: &mut SplitMix64, buf: &mut String) {
    use std::fmt::Write as _;
    let _ = match rng.below(6) {
        0 => write!(buf, "_{}", rng.below(10_000)),
        1 => write!(buf, " ({})", 2 + rng.below(8)),
        2 => write!(buf, " {}", 1995 + rng.below(31)),
        3 => write!(
            buf,
            "_v{}.{}.{}",
            rng.below(10),
            rng.below(20),
            rng.below(100)
        ),
        4 => write!(buf, "_{:03}", rng.below(1000)),
        _ => write!(buf, "{}", rng.below(200)),
    };
}

fn push_extension(rng: &mut SplitMix64, buf: &mut String) {
    let total: u32 = EXTENSIONS.iter().map(|(_, w)| w).sum();
    buf.push('.');
    buf.push_str(rng.weighted(EXTENSIONS, total));
}

/// A name of exactly 255 UTF-16 units (emoji first, so the ASCII tail can be
/// cut to the exact length).
fn long_name(rng: &mut SplitMix64, buf: &mut String, with_extension: bool) {
    buf.clear();
    if rng.below(2) == 0 {
        for _ in 0..(5 + rng.below(30)) {
            buf.push('🎉');
        }
    }
    while units(buf) < 300 {
        buf.push_str(pick_str(rng, WORDS));
        buf.push('_');
    }
    let ext = if with_extension { ".txt" } else { "" };
    let target = MAX_UNITS - ext.len();
    let mut cut = String::with_capacity(buf.len());
    let mut u = 0;
    for c in buf.chars() {
        if u + c.len_utf16() > target {
            break;
        }
        cut.push(c);
        u += c.len_utf16();
    }
    // The tail is ASCII, so the cut is exact; keep the last char a letter.
    if cut.ends_with('_') {
        cut.pop();
        cut.push('z');
    }
    *buf = cut;
    buf.push_str(ext);
}

fn file_name(rng: &mut SplitMix64, buf: &mut String) {
    buf.clear();
    let r = rng.below(10_000);
    match r {
        0..900 => buf.push_str(pick_str(rng, COMMON_FILES)),
        900..1000 => buf.push_str(pick_str(rng, DOTFILES)),
        1000..1003 => long_name(rng, buf, true),
        1003..1250 => {
            buf.push_str(pick_str(rng, NON_ASCII));
            if rng.below(2) == 0 {
                buf.push(' ');
                push_word(rng, buf, 0, true);
            }
            if rng.below(10) < 3 {
                push_number(rng, buf);
            }
            push_extension(rng, buf);
        }
        1250..1700 => {
            use std::fmt::Write as _;
            let _ = match rng.below(3) {
                0 => write!(buf, "IMG_{:04}.jpg", rng.below(10_000)),
                1 => write!(buf, "DSC{:05}.JPG", rng.below(100_000)),
                _ => write!(
                    buf,
                    "Screenshot {}-{:02}-{:02} {:06}.png",
                    2015 + rng.below(11),
                    1 + rng.below(12),
                    1 + rng.below(28),
                    rng.below(240_000)
                ),
            };
        }
        _ => {
            push_words(rng, buf, 3);
            if rng.below(100) < 35 {
                push_number(rng, buf);
            }
            if rng.below(100) < 3 {
                buf.push_str(pick_str(rng, PUNCTUATION));
            }
            sanitize_end(buf);
            // 8% have no extension.
            if rng.below(100) >= 8 {
                push_extension(rng, buf);
            }
        }
    }
    sanitize_end(buf);
}

fn folder_name(rng: &mut SplitMix64, buf: &mut String) {
    use std::fmt::Write as _;
    buf.clear();
    match rng.below(10_000) {
        0..2500 => buf.push_str(pick_str(rng, COMMON_FOLDERS)),
        2500..2600 => buf.push_str(pick_str(rng, DOT_FOLDERS)),
        2600..2900 => {
            buf.push_str(pick_str(rng, NON_ASCII));
            if rng.below(2) == 0 {
                buf.push(' ');
                push_word(rng, buf, 45, true);
            }
        }
        2900..3100 => {
            let _ = write!(
                buf,
                "{{{:08X}-{:04X}-{:04X}-{:04X}-{:012X}}}",
                rng.below(1 << 32),
                rng.below(1 << 16),
                rng.below(1 << 16),
                rng.below(1 << 16),
                rng.below(1 << 48)
            );
        }
        3100..3400 => {
            let _ = match rng.below(3) {
                0 => write!(
                    buf,
                    "{}.{}.{}",
                    rng.below(20),
                    rng.below(10),
                    rng.below(100)
                ),
                1 => write!(buf, "v{}.{}", 1 + rng.below(9), rng.below(10)),
                _ => write!(
                    buf,
                    "{}.0.{}.{}",
                    6 + rng.below(5),
                    rng.below(30_000),
                    rng.below(5000)
                ),
            };
        }
        3400..3402 => long_name(rng, buf, false),
        _ => {
            push_words(rng, buf, 2);
            if rng.below(100) < 20 {
                push_number(rng, buf);
            }
        }
    }
    sanitize_end(buf);
}

/// Log-normal size (median about 10 KB, log2 standard deviation 3), with 2%
/// empty files and 0.05% of 1 to 16 GiB. Integer arithmetic only.
fn file_size(rng: &mut SplitMix64) -> u64 {
    match rng.below(10_000) {
        0..200 => 0,
        200..205 => (1 << 30) + rng.below(15 << 30),
        _ => {
            // Irwin-Hall: the sum of 12 uniform 16-bit values is close to
            // normal with standard deviation 65536.
            let mut sum: i64 = 0;
            for _ in 0..3 {
                let x = rng.next_u64();
                for k in 0..4 {
                    sum += ((x >> (16 * k)) & 0xFFFF) as i64;
                }
            }
            let z = sum - 12 * 32_768;
            // log2(size) in 16.16 fixed point: 13.3 + 3 z.
            let l = (871_629 + 3 * z).clamp(0, 40 << 16) as u64;
            let (int, frac) = (l >> 16, l & 0xFFFF);
            // 2^frac ~ 1 + frac (linear; good enough for realism).
            ((1u64 << int) * (65_536 + frac)) >> 16
        }
    }
}

/// Date modified skewed towards recent years; date created usually earlier
/// (up to 2 years), sometimes later (copied files).
fn dates(rng: &mut SplitMix64) -> (u64, u64) {
    let span = DATE_END - DATE_START;
    let modified = DATE_START + rng.below(span).max(rng.below(span));
    let created = if rng.below(100) < 85 {
        modified - rng.below((modified - DATE_START).min(730 * TICKS_PER_DAY) + 1)
    } else {
        modified + rng.below((DATE_END - modified).min(1095 * TICKS_PER_DAY) + 1)
    };
    (modified, created)
}

fn file_attributes(rng: &mut SplitMix64, name: &str) -> u32 {
    if name.eq_ignore_ascii_case("desktop.ini") || name.eq_ignore_ascii_case("Thumbs.db") {
        return FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM | FILE_ATTRIBUTE_ARCHIVE;
    }
    let mut a = if rng.below(100) < 10 {
        FILE_ATTRIBUTE_NORMAL
    } else {
        FILE_ATTRIBUTE_ARCHIVE
    };
    let r = rng.below(1000);
    if r < 20 {
        a |= FILE_ATTRIBUTE_READONLY;
    } else if r < 45 {
        a |= FILE_ATTRIBUTE_HIDDEN;
    } else if r < 53 {
        a |= FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM;
    }
    // NORMAL is only valid alone.
    if a != FILE_ATTRIBUTE_NORMAL && a & FILE_ATTRIBUTE_NORMAL != 0 {
        a &= !FILE_ATTRIBUTE_NORMAL;
    }
    a
}

fn folder_attributes(rng: &mut SplitMix64, name: &str) -> u32 {
    let mut a = FILE_ATTRIBUTE_DIRECTORY;
    let r = rng.below(1000);
    if (name.starts_with('.') && r < 500) || r < 30 {
        a |= FILE_ATTRIBUTE_HIDDEN;
    } else if r < 35 {
        a |= FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM;
    } else if r < 45 {
        a |= FILE_ATTRIBUTE_READONLY;
    }
    a
}

#[cfg(test)]
mod tests;
