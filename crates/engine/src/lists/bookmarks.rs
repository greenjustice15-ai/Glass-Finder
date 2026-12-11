//! Bookmarks (`Bookmarks.csv`, PARITY BM-001 to BM-004).
//!
//! A bookmark is a search plus the settings it remembers: match settings,
//! filter, sort, and optionally a macro name and a keyboard shortcut.
//! Everything 1.5 also writes columns for the view, the index, a file list,
//! an ETP host and an icon; they are read and kept (`extra`) so a file from
//! Everything round-trips, but Glass Finder does not use them yet.

use super::{MatchFlags, Table, bit, flag, text};

/// A bookmark.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bookmark {
    /// The name.
    pub name: String,
    /// A folder in the bookmark menu (`Work\Reports`), or empty for the top
    /// level.
    pub folder: String,
    /// The search text.
    pub search: String,
    /// The match settings.
    pub flags: MatchFlags,
    /// The filter name, or empty for none.
    pub filter: String,
    /// The sort column's name (`Name`, `Path`, `Size`, `Date Modified` ...),
    /// or empty for "keep the current sort".
    pub sort: String,
    /// Sort descending.
    pub descending: bool,
    /// A macro name, or empty.
    pub macro_name: String,
    /// A keyboard shortcut, or empty.
    pub key: String,
    /// Columns Glass Finder does not use, as (header, value).
    pub extra: Vec<(String, String)>,
}

/// The bookmark list, in menu order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bookmarks(pub Vec<Bookmark>);

/// Columns read into [`Bookmark`] fields (as [`super::column_key`] gives them).
const KNOWN: [&str; 26] = [
    "name",
    "folder",
    "search",
    "filter",
    "sort",
    "descending",
    "sortascending",
    "ascending",
    "macro",
    "key",
    "keyboardshortcut",
    "case",
    "matchcase",
    "wholeword",
    "matchwholeword",
    "wholewords",
    "path",
    "matchpath",
    "diacritics",
    "diacritic",
    "matchdiacritics",
    "prefix",
    "suffix",
    "ignorepunctuation",
    "ignorewhitespace",
    "regex",
];

impl Bookmarks {
    /// Reads `Bookmarks.csv`.
    pub fn read(data: &[u8]) -> Self {
        let t = Table::read(data);
        let Some(name) = t.column(&["Name"]) else {
            return Self::default();
        };
        let folder = t.column(&["Folder"]);
        let search = t.column(&["Search"]);
        let filter = t.column(&["Filter"]);
        let sort = t.column(&["Sort"]);
        let descending = t.column(&["Descending"]);
        let ascending = t.column(&["Sort Ascending", "Ascending"]);
        let macro_col = t.column(&["Macro"]);
        let key = t.column(&["Key", "Keyboard Shortcut"]);
        let known: Vec<usize> = (0..t.header.len())
            .filter(|&i| KNOWN.contains(&super::column_key(&t.header[i]).as_str()))
            .collect();
        let bookmarks = t
            .rows
            .iter()
            .map(|row| {
                let key = text(row, key);
                Bookmark {
                    name: text(row, Some(name)),
                    folder: text(row, folder),
                    search: text(row, search),
                    flags: MatchFlags::read(&t, row),
                    filter: text(row, filter),
                    sort: text(row, sort),
                    descending: if descending.is_some() {
                        flag(row, descending)
                    } else {
                        ascending.is_some() && !flag(row, ascending)
                    },
                    macro_name: text(row, macro_col),
                    key: if key.trim() == "0" {
                        String::new()
                    } else {
                        key
                    },
                    extra: (0..t.header.len())
                        .filter(|i| !known.contains(i))
                        .map(|i| (t.header[i].clone(), text(row, Some(i))))
                        .collect(),
                }
            })
            .collect();
        Self(bookmarks)
    }

    /// Writes `Bookmarks.csv`: Glass Finder's columns, then the extra columns
    /// of the first bookmark that has any (Everything's own files give every
    /// row the same columns).
    pub fn write(&self) -> Vec<u8> {
        let extra_header: Vec<String> = self
            .0
            .iter()
            .find(|b| !b.extra.is_empty())
            .map(|b| b.extra.iter().map(|(h, _)| h.clone()).collect())
            .unwrap_or_default();
        let mut header: Vec<String> = vec!["Name".into(), "Folder".into()];
        header.extend(MatchFlags::COLUMNS.iter().map(|s| (*s).to_owned()));
        header
            .extend(["Search", "Filter", "Sort", "Descending", "Macro", "Key"].map(str::to_owned));
        let own = header.len();
        header.extend(extra_header.iter().cloned());
        let rows = self
            .0
            .iter()
            .map(|b| {
                let mut r = vec![b.name.clone(), b.folder.clone()];
                r.extend(b.flags.fields());
                r.extend([
                    b.search.clone(),
                    b.filter.clone(),
                    b.sort.clone(),
                    bit(b.descending),
                    b.macro_name.clone(),
                    b.key.clone(),
                ]);
                for h in &extra_header {
                    r.push(
                        b.extra
                            .iter()
                            .find(|(k, _)| k == h)
                            .map(|(_, v)| v.clone())
                            .unwrap_or_default(),
                    );
                }
                r
            })
            .collect();
        let text_cols: Vec<usize> = [0, 1, 11, 12, 13, 15, 16]
            .into_iter()
            .chain(own..own + extra_header.len())
            .collect();
        Table { header, rows }.write(&text_cols)
    }

    /// The bookmark named `name` (case ignored).
    pub fn find(&self, name: &str) -> Option<&Bookmark> {
        let key = name.to_lowercase();
        self.0.iter().find(|b| b.name.to_lowercase() == key)
    }
}
