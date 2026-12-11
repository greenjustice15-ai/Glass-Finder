//! Filters (`Filters.csv`, PARITY FLT-001 to FLT-011).
//!
//! A filter is a named search with its own match settings; while it is
//! active its search is combined with the search box (D-051). A filter with a
//! macro name also defines that macro (`audio:`), and it may have a keyboard
//! shortcut.

use super::{Table, bit, flag, text};
use crate::query::SearchOptions;
use crate::query::lex::Macro;
use crate::query::parse::macro_extensions;

/// The match settings a filter or bookmark carries (PARITY 1.4).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct MatchFlags {
    /// Match case.
    pub case: bool,
    /// Match whole words.
    pub whole_word: bool,
    /// Match path.
    pub path: bool,
    /// Match diacritics.
    pub diacritics: bool,
    /// Match prefix (1.5).
    pub prefix: bool,
    /// Match suffix (1.5).
    pub suffix: bool,
    /// Ignore punctuation (1.5).
    pub ignore_punctuation: bool,
    /// Ignore white space (1.5).
    pub ignore_whitespace: bool,
    /// The search is one regular expression.
    pub regex: bool,
}

impl MatchFlags {
    /// `base` with these settings.
    pub fn apply(&self, base: &SearchOptions) -> SearchOptions {
        SearchOptions {
            match_case: self.case,
            match_whole_word: self.whole_word,
            match_path: self.path,
            match_diacritics: self.diacritics,
            match_prefix: self.prefix,
            match_suffix: self.suffix,
            ignore_punctuation: self.ignore_punctuation,
            ignore_whitespace: self.ignore_whitespace,
            regex: self.regex,
            ..*base
        }
    }

    /// The settings as modifiers (`case:path:`), for a macro that stands for
    /// a filter. `regex:` is not included (see [`Filter::macro_text`]).
    pub fn modifiers(&self) -> String {
        let mut s = String::new();
        for (on, name) in [
            (self.case, "case:"),
            (self.whole_word, "ww:"),
            (self.path, "path:"),
            (self.diacritics, "diacritics:"),
            (self.prefix, "prefix:"),
            (self.suffix, "suffix:"),
            (self.ignore_punctuation, "ignore-punctuation:"),
            (self.ignore_whitespace, "ignore-whitespace:"),
        ] {
            if on {
                s.push_str(name);
            }
        }
        s
    }

    /// Reads the settings from a row (Everything's column names).
    pub(crate) fn read(t: &Table, row: &[String]) -> Self {
        Self {
            case: flag(row, t.column(&["Case", "Match Case"])),
            whole_word: flag(
                row,
                t.column(&["Whole Word", "Match Whole Word", "Whole Words"]),
            ),
            path: flag(row, t.column(&["Path", "Match Path"])),
            diacritics: flag(
                row,
                t.column(&["Diacritics", "Diacritic", "Match Diacritics"]),
            ),
            prefix: flag(row, t.column(&["Prefix", "Match Prefix"])),
            suffix: flag(row, t.column(&["Suffix", "Match Suffix"])),
            ignore_punctuation: flag(row, t.column(&["Ignore Punctuation"])),
            ignore_whitespace: flag(row, t.column(&["Ignore Whitespace", "Ignore White-space"])),
            regex: flag(row, t.column(&["Regex"])),
        }
    }

    /// Column names, in the order [`MatchFlags::fields`] gives them.
    pub(crate) const COLUMNS: [&'static str; 9] = [
        "Case",
        "Whole Word",
        "Path",
        "Diacritics",
        "Prefix",
        "Suffix",
        "Ignore Punctuation",
        "Ignore Whitespace",
        "Regex",
    ];

    pub(crate) fn fields(&self) -> [String; 9] {
        [
            bit(self.case),
            bit(self.whole_word),
            bit(self.path),
            bit(self.diacritics),
            bit(self.prefix),
            bit(self.suffix),
            bit(self.ignore_punctuation),
            bit(self.ignore_whitespace),
            bit(self.regex),
        ]
    }
}

/// A filter.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    /// The name shown in menus and the status bar.
    pub name: String,
    /// The search it adds; empty for "Everything" (no restriction).
    pub search: String,
    /// Its match settings.
    pub flags: MatchFlags,
    /// A macro name (`audio` makes `audio:`), or empty.
    pub macro_name: String,
    /// A keyboard shortcut (`Ctrl+Shift+1`), or empty.
    pub key: String,
}

impl Filter {
    /// True for a filter that restricts nothing (the "Everything" filter).
    pub fn is_everything(&self) -> bool {
        self.search.trim().is_empty()
    }

    /// The search text a macro of this filter stands for: the search with
    /// the filter's settings as modifiers on a group (`case:<...>`). A regex
    /// filter becomes one `regex:` term.
    pub fn macro_text(&self) -> String {
        if self.flags.regex {
            let quoted = self.search.replace('"', "&quot:");
            return format!("{}regex:\"{quoted}\"", self.flags.modifiers());
        }
        let mods = self.flags.modifiers();
        if mods.is_empty() {
            self.search.clone()
        } else {
            format!("{mods}<{}>", self.search)
        }
    }
}

/// The filter list, in menu order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Filters(pub Vec<Filter>);

impl Default for Filters {
    fn default() -> Self {
        Self::defaults()
    }
}

/// Everything 1.4 writes the default filters' names as resource ids.
const DEFAULT_IDS: [(&str, &str); 9] = [
    ("EVERYTHING", "Everything"),
    ("AUDIO", "Audio"),
    ("COMPRESSED", "Compressed"),
    ("DOCUMENT", "Document"),
    ("EXECUTABLE", "Executable"),
    ("FOLDER", "Folder"),
    ("IMAGE", "Image"),
    ("PICTURE", "Image"),
    ("VIDEO", "Video"),
];

impl Filters {
    /// Everything's default filters (FLT-001, FLT-003): Everything, Audio,
    /// Compressed, Document, Executable, Folder, Image, Video, with the
    /// extension lists of 1.5.0.1424b and the macros `audio:`, `zip:`,
    /// `doc:`, `exe:`, `image:` and `video:`.
    pub fn defaults() -> Self {
        let ext = |name: &str, m: Macro, macro_name: &str| Filter {
            name: name.to_owned(),
            search: format!("ext:{}", macro_extensions(m)),
            macro_name: macro_name.to_owned(),
            ..Filter::default()
        };
        Self(vec![
            Filter {
                name: "Everything".into(),
                ..Filter::default()
            },
            ext("Audio", Macro::Audio, "audio"),
            ext("Compressed", Macro::Compressed, "zip"),
            ext("Document", Macro::Document, "doc"),
            ext("Executable", Macro::Executable, "exe"),
            Filter {
                name: "Folder".into(),
                search: "folder:".into(),
                ..Filter::default()
            },
            ext("Image", Macro::Image, "image"),
            ext("Video", Macro::Video, "video"),
        ])
    }

    /// Reads `Filters.csv`. A file without a `Name` column gives no filters.
    pub fn read(data: &[u8]) -> Self {
        let t = Table::read(data);
        let Some(name) = t.column(&["Name"]) else {
            return Self(Vec::new());
        };
        let search = t.column(&["Search", "Search Text"]);
        let macro_col = t.column(&["Macro"]);
        let key = t.column(&["Key", "Keyboard Shortcut"]);
        let filters = t
            .rows
            .iter()
            .map(|row| {
                let raw = text(row, Some(name));
                let name = DEFAULT_IDS
                    .iter()
                    .find(|(id, _)| *id == raw)
                    .map_or(raw, |(_, n)| (*n).to_owned());
                let key = text(row, key);
                Filter {
                    name,
                    search: text(row, search),
                    flags: MatchFlags::read(&t, row),
                    macro_name: text(row, macro_col),
                    // Everything stores shortcuts as numbers; 0 is none.
                    key: if key.trim() == "0" {
                        String::new()
                    } else {
                        key
                    },
                }
            })
            .collect();
        Self(filters)
    }

    /// Writes `Filters.csv`.
    pub fn write(&self) -> Vec<u8> {
        let mut header = vec!["Name".to_owned()];
        header.extend(MatchFlags::COLUMNS.iter().map(|s| (*s).to_owned()));
        header.extend(["Search", "Macro", "Key"].map(str::to_owned));
        let rows = self
            .0
            .iter()
            .map(|f| {
                let mut r = vec![f.name.clone()];
                r.extend(f.flags.fields());
                r.extend([f.search.clone(), f.macro_name.clone(), f.key.clone()]);
                r
            })
            .collect();
        Table { header, rows }.write(&[0, 10, 11, 12])
    }

    /// The filter named `name` (case ignored).
    pub fn find(&self, name: &str) -> Option<&Filter> {
        let key = name.to_lowercase();
        self.0.iter().find(|f| f.name.to_lowercase() == key)
    }
}
