//! The user's lists, in Everything's CSV files (ARCHITECTURE section 10):
//! filters (`Filters.csv`), user macros (`Macros.csv`), bookmarks
//! (`Bookmarks.csv`), search history (`Search History.csv`) and run history
//! (`Run History.csv`). PARITY sections 1.11, 1.13 and 1.14.
//!
//! Every file is a CSV table with a header line. Columns are found by their
//! header name (case and spaces ignored, Everything's 1.4 and 1.5 spellings
//! both accepted), so a file written by either Everything version or by
//! Glass Finder reads the same, and unknown columns are skipped. Glass Finder
//! writes Everything's column names: UTF-8 without a byte order mark, CRLF
//! line ends, text fields in double quotes (`""` for a quote), numbers bare
//! (decision D-050).

mod bookmarks;
mod filters;
mod history;
mod macros;

pub use bookmarks::{Bookmark, Bookmarks};
pub use filters::{Filter, Filters, MatchFlags};
pub use history::{HistoryOrder, RunHistory, RunRecord, SearchHistory, SearchRecord, path_key};
pub use macros::{UserMacro, UserMacros};

use crate::efu::csv::{CsvReader, field};

/// A CSV table: a header and rows of text fields.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Table {
    /// Column names as written.
    pub header: Vec<String>,
    /// Records; a row may have fewer fields than the header.
    pub rows: Vec<Vec<String>>,
}

impl Table {
    /// Reads a table. The first record is the header; empty lines are
    /// skipped. Invalid UTF-8 is replaced (U+FFFD).
    pub fn read(data: &[u8]) -> Self {
        let mut reader = CsvReader::new(data);
        let mut buf = Vec::new();
        let mut ends = Vec::new();
        let mut table = Self::default();
        let mut first = true;
        while reader.next_record(&mut buf, &mut ends).is_some() {
            if ends.len() == 1 && ends[0] == 0 {
                continue; // an empty line
            }
            let fields: Vec<String> = (0..ends.len())
                .map(|i| String::from_utf8_lossy(field(&buf, &ends, i).unwrap_or(&[])).into_owned())
                .collect();
            if first {
                table.header = fields;
                first = false;
            } else {
                table.rows.push(fields);
            }
        }
        table
    }

    /// The index of the first column whose name is one of `names` (compared
    /// after [`column_key`]).
    pub fn column(&self, names: &[&str]) -> Option<usize> {
        let keys: Vec<String> = names.iter().map(|n| column_key(n)).collect();
        self.header
            .iter()
            .position(|h| keys.iter().any(|k| *k == column_key(h)))
    }

    /// Writes the table: UTF-8, CRLF, every field of a column in `text_columns`
    /// quoted, the others bare (quoted anyway when they need it).
    pub fn write(&self, text_columns: &[usize]) -> Vec<u8> {
        let mut out = String::new();
        let line = |out: &mut String, fields: &[String], header: bool| {
            for (i, f) in fields.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                let quote = (!header && text_columns.contains(&i)) || needs_quotes(f);
                if quote {
                    out.push('"');
                    out.push_str(&f.replace('"', "\"\""));
                    out.push('"');
                } else {
                    out.push_str(f);
                }
            }
            out.push_str("\r\n");
        };
        line(&mut out, &self.header, true);
        for r in &self.rows {
            line(&mut out, r, false);
        }
        out.into_bytes()
    }
}

fn needs_quotes(f: &str) -> bool {
    f.contains([',', '"', '\n', '\r']) || f.starts_with(' ') || f.ends_with(' ')
}

/// A header name as compared: lower case, without spaces, `-` and `_`.
pub fn column_key(name: &str) -> String {
    name.chars()
        .filter(|c| !matches!(c, ' ' | '-' | '_'))
        .flat_map(char::to_lowercase)
        .collect()
}

/// Reads a field of `row` as a flag: `1` (or any non-zero number, `true`,
/// `yes`) is on.
pub(crate) fn flag(row: &[String], col: Option<usize>) -> bool {
    let Some(v) = col.and_then(|c| row.get(c)) else {
        return false;
    };
    let v = v.trim();
    v.parse::<i64>().map_or_else(
        |_| v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("yes"),
        |n| n != 0,
    )
}

/// A text field of `row`; empty when the column or the field is missing.
pub(crate) fn text(row: &[String], col: Option<usize>) -> String {
    col.and_then(|c| row.get(c)).cloned().unwrap_or_default()
}

/// A number field of `row`; 0 when missing or unreadable.
pub(crate) fn number(row: &[String], col: Option<usize>) -> u64 {
    col.and_then(|c| row.get(c))
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(0)
}

pub(crate) fn bit(b: bool) -> String {
    if b { "1" } else { "0" }.to_owned()
}

/// The macro table of the user's lists (FLT-004, BM-003): `Macros.csv`
/// first, then filters, then bookmarks with a macro name; the first
/// definition of a name wins. A filter's or bookmark's macro stands for its
/// search with its match settings ([`Filter::macro_text`]).
pub fn macro_table(
    macros: &UserMacros,
    filters: &Filters,
    bookmarks: &Bookmarks,
) -> crate::query::macros::Macros {
    let mut t = crate::query::macros::Macros::new();
    for m in &macros.0 {
        t.insert(&m.name, &m.search);
    }
    for f in &filters.0 {
        if !f.macro_name.trim().is_empty() {
            t.insert(&f.macro_name, &f.macro_text());
        }
    }
    for b in &bookmarks.0 {
        if !b.macro_name.trim().is_empty() {
            let as_filter = Filter {
                search: b.search.clone(),
                flags: b.flags,
                ..Filter::default()
            };
            t.insert(&b.macro_name, &as_filter.macro_text());
        }
    }
    t
}

#[cfg(test)]
mod tests;
