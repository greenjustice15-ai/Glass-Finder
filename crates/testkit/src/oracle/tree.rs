//! The tree the oracle searches: the synthetic tree of [`TREE_SPEC`] and a
//! root `P:` of probe entries, names chosen to settle the decisions marked
//! VERIFY in PARITY (case folding outside ASCII, diacritics, punctuation,
//! dots, wildcard characters in names, siblings). Both go into one EFU file
//! list, which Everything indexes as a file list and the engine reads with
//! its EFU reader, so both search the same entries with the same sizes,
//! dates and attributes.
//!
//! Golden files name results by row: the entry's index in this file list.

use crate::synth::{SynthSpec, SynthTree};

/// The synthetic part: 20 000 entries, the default seed.
pub const TREE_SPEC: SynthSpec = SynthSpec::new(20_000);

/// Version of the probe list. Bump it with any change; golden files record it.
pub const PROBES_VERSION: u32 = 1;

/// Probe entries under `P:`, parents before children; a trailing `\` marks
/// a folder.
pub const PROBES: &[&str] = &[
    // D-023: case outside ASCII.
    "Case\\",
    "Case\\İstanbul.txt",
    "Case\\ıstanbul.txt",
    "Case\\istanbul.log",
    "Case\\\u{212A}elvin.txt",
    "Case\\kelvin.log",
    "Case\\straße.txt",
    "Case\\STRASSE.log",
    "Case\\ẞIG.txt",
    "Case\\Σίσυφος.txt",
    "Case\\ΣΊΣΥΦΟΣ.log",
    "Case\\ｒｅｐｏｒｔ full width.txt",
    "Case\\ǅungla.txt",
    "Case\\ΑΩ.txt",
    // D-024: diacritics.
    "Diacritics\\",
    "Diacritics\\øre.txt",
    "Diacritics\\ore.txt",
    "Diacritics\\æble.txt",
    "Diacritics\\aeble.txt",
    "Diacritics\\café.txt",
    "Diacritics\\cafe\u{301} combining.txt",
    "Diacritics\\Ångström.txt",
    "Diacritics\\łódź.txt",
    "Diacritics\\naïve.txt",
    "Diacritics\\한국어.txt",
    "Diacritics\\日本語.txt",
    // Punctuation and white space.
    "Punct\\",
    "Punct\\re-port.txt",
    "Punct\\re port.txt",
    "Punct\\re_port.txt",
    "Punct\\re.port.txt",
    "Punct\\report.txt",
    "Punct\\Re–Port en dash.txt",
    "Punct\\re\u{3000}port ideographic.txt",
    "Punct\\a&b.txt",
    "Punct\\a;b.txt",
    "Punct\\a,b.txt",
    "Punct\\100%.txt",
    "Punct\\it's.txt",
    "Punct\\(1) copy.txt",
    // Characters that are wildcards or operators in a search.
    "Wild\\",
    "Wild\\[draft].txt",
    "Wild\\[a-c].txt",
    "Wild\\#1.txt",
    "Wild\\a#b.txt",
    "Wild\\b.txt",
    "Wild\\ab.txt",
    "Wild\\abc.txt",
    "Wild\\a b c.txt",
    "Wild\\x!y.txt",
    "Wild\\x^y.txt",
    "Wild\\x$y.txt",
    "Wild\\x~y.txt",
    "Wild\\{brace}.txt",
    // Dots and extensions.
    "Dots\\",
    "Dots\\.gitignore",
    "Dots\\archive.tar.gz",
    "Dots\\noext",
    "Dots\\trailing.",
    "Dots\\..double.txt",
    "Dots\\a.b.c.d",
    "Dots\\UPPER.TXT",
    "Dots\\mixed.Txt",
    "Dots\\.hidden.d\\",
    "Dots\\.hidden.d\\inside.txt",
    "Dots\\folder.with.dots\\",
    "Dots\\folder.with.dots\\file",
    // Siblings and stems.
    "Photos\\",
    "Photos\\photo1.jpg",
    "Photos\\photo1.raw",
    "Photos\\photo2.jpg",
    "Photos\\PHOTO3.JPG",
    "Photos\\photo3.raw",
    "Photos\\photo4.raw",
    "Photos\\photo1\\",
    "Photos\\photo1\\x.txt",
    // The tree: empty folders, depth, same names in several folders.
    "Tree\\",
    "Tree\\empty\\",
    "Tree\\a\\",
    "Tree\\a\\b\\",
    "Tree\\a\\b\\c\\",
    "Tree\\a\\b\\c\\d\\",
    "Tree\\a\\b\\c\\d\\deep.txt",
    "Tree\\a\\README.md",
    "Tree\\a\\b\\readme.MD",
    "Tree\\a\\b\\c\\Readme.md",
    "Tree\\one\\",
    "Tree\\one\\only.txt",
];

/// The oracle's file list.
pub struct OracleTree {
    /// The EFU file list.
    pub efu: Vec<u8>,
    /// Full path of each row (Everything's form: `C:\a\b.txt`, a root `C:`).
    pub paths: Vec<String>,
    /// Folder flag of each row.
    pub folders: Vec<bool>,
    /// Rows of the synthetic part (the probes follow).
    pub synth_rows: usize,
}

/// FILETIME of 2020-01-01T00:00:00Z.
const PROBE_DATE: u64 = 132_223_104_000_000_000;
const DAY: u64 = 864_000_000_000;

impl OracleTree {
    /// Builds the tree (deterministic).
    pub fn build() -> Self {
        Self::with_spec(&TREE_SPEC)
    }

    /// The probes after another synthetic tree (for tests that need a
    /// smaller one).
    ///
    /// # Panics
    ///
    /// When the spec is not valid.
    pub fn with_spec(spec: &SynthSpec) -> Self {
        let synth: SynthTree = spec.generate().expect("valid spec");
        let mut efu = synth.efu_bytes();
        let mut paths: Vec<String> = (0..synth.len()).map(|i| synth.full_path(i)).collect();
        let mut folders: Vec<bool> = synth.iter().map(|e| e.is_folder).collect();
        let synth_rows = paths.len();
        // The probe root, then the probes.
        let mut rows: Vec<(String, bool)> = vec![("P:".to_owned(), true)];
        for p in PROBES {
            let folder = p.ends_with('\\');
            rows.push((format!("P:\\{}", p.trim_end_matches('\\')), folder));
        }
        for (i, (path, folder)) in rows.into_iter().enumerate() {
            let i = i as u64;
            let mut line = String::from("\"");
            line.push_str(&path.replace('"', "\"\""));
            if folder {
                line.push('\\');
            }
            line.push_str("\",");
            if !folder {
                line.push_str(&(1000 * (i % 37) + i).to_string());
            }
            let modified = PROBE_DATE + DAY * (i * 7 % 400) + i * 3_600_000_000;
            let created = PROBE_DATE - DAY * (i % 90);
            // Hidden every 11th entry; folders 16, files archive.
            let mut attributes: u64 = if folder { 16 } else { 32 };
            if i % 11 == 5 {
                attributes |= 2;
            }
            line.push_str(&format!(",{modified},{created},{attributes}\r\n"));
            efu.extend_from_slice(line.as_bytes());
            paths.push(path);
            folders.push(folder);
        }
        Self {
            efu,
            paths,
            folders,
            synth_rows,
        }
    }

    /// FNV-1a 64 of the file list: golden files record it.
    pub fn hash(&self) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for &b in &self.efu {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        h
    }

    /// Row of each full path, compared ignoring ASCII case (Everything
    /// may report a path in its own case).
    pub fn rows_by_path(&self) -> std::collections::HashMap<String, usize> {
        self.paths
            .iter()
            .enumerate()
            .map(|(i, p)| (p.to_ascii_lowercase(), i))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probes_are_well_formed() {
        let tree = OracleTree::build();
        assert_eq!(tree.paths.len(), tree.synth_rows + PROBES.len() + 1);
        assert_eq!(tree.paths[tree.synth_rows], "P:");
        let by_path = tree.rows_by_path();
        assert_eq!(by_path.len(), tree.paths.len(), "paths are distinct");
        for (i, p) in tree.paths.iter().enumerate().skip(tree.synth_rows + 1) {
            let parent = &p[..p.rfind('\\').expect("below P:")];
            let row = by_path[&parent.to_ascii_lowercase()];
            assert!(row < i && tree.folders[row], "{p}: parent first");
        }
        // One EFU line per row, after the header.
        let text = std::str::from_utf8(&tree.efu).expect("UTF-8");
        assert_eq!(text.lines().count(), tree.paths.len() + 1);
        assert_eq!(tree.hash(), OracleTree::build().hash());
    }
}
