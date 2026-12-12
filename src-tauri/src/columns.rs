//! Result columns as the UI names them (M3.4, PARITY 3.1 and 3.2): sort
//! keys, the values of extra columns in rows, the run history as a source
//! of values, and the list of columns the Add Columns dialog offers.
//!
//! The UI names a column by its property name from the catalog (`name`,
//! `path`, `size`, `date-modified`, `extension`, `run-count`, ...; any of
//! the 572 names). `name`, `path`, `size` and `date-modified` have saved
//! orders; `path` is the folder path column (Everything's Path column).

use gf_engine::index::store::{EntryId, Store};
use gf_engine::lists::RunRecord;
use gf_engine::props::{self, PropertyId, PropertyKind, ids};
use gf_engine::query::CancelToken;
use gf_engine::results::{ExtraValues, SortColumn, SortKey, SortSpec};
use serde::Serialize;
use std::collections::HashMap;
use std::sync::Arc;

use crate::core::filetime_to_unix_ms;

/// The sort key for a column name; `None` for an unknown name.
pub fn sort_key(name: &str) -> Option<SortKey> {
    let name = name.trim();
    Some(match name.to_ascii_lowercase().as_str() {
        "" | "name" => SortKey::Column(SortColumn::Name),
        "path" => SortKey::Column(SortColumn::Path),
        "size" => SortKey::Column(SortColumn::Size),
        "datemodified" | "date-modified" | "dm" => SortKey::Column(SortColumn::DateModified),
        _ => SortKey::Property(props::lookup(name)?),
    })
}

/// A sort spec from up to three column names and directions; names that are
/// empty or unknown are left out (the primary falls back to the name).
pub fn sort_spec(keys: &[(&str, bool)], mix: bool) -> SortSpec {
    let mut spec = SortSpec {
        keys: Vec::new(),
        mix,
    };
    for (i, (name, descending)) in keys.iter().enumerate() {
        if i > 0 && name.trim().is_empty() {
            continue;
        }
        let key = sort_key(name).unwrap_or(SortKey::Column(SortColumn::Name));
        if !spec.keys.iter().any(|(k, _)| *k == key) {
            spec.keys.push((key, *descending));
        }
    }
    spec
}

/// True when a spec reads values kept outside the store (the run history,
/// recent changes).
pub fn uses_runs(spec: &SortSpec) -> bool {
    spec.keys
        .iter()
        .any(|(k, _)| matches!(k, SortKey::Property(p) if is_extra(*p)))
}

/// A property whose values the app keeps: run count, date run (HIST-006)
/// and date recently changed (IDX-047).
pub fn is_extra(p: PropertyId) -> bool {
    p == ids::RUN_COUNT || p == ids::DATE_RUN || p == ids::DATE_RECENTLY_CHANGED
}

/// Values the app keeps: the run history's run count and date run
/// (HIST-006), and the date recently changed of the live index (IDX-047,
/// FILETIME by entry).
pub struct RunValues(
    pub Arc<HashMap<EntryId, RunRecord>>,
    pub Arc<HashMap<EntryId, u64>>,
);

impl ExtraValues for RunValues {
    fn has(&self, property: PropertyId) -> bool {
        is_extra(property)
    }

    fn value(&self, property: PropertyId, entry: EntryId) -> props::Value {
        if property == ids::DATE_RECENTLY_CHANGED {
            return self
                .1
                .get(&entry)
                .map_or(props::Value::Unknown, |&t| props::Value::Number(t));
        }
        match self.0.get(&entry) {
            Some(r) if property == ids::RUN_COUNT => props::Value::Number(r.count),
            Some(r) if property == ids::DATE_RUN && r.last != 0 => props::Value::Number(r.last),
            _ => props::Value::Unknown,
        }
    }
}

/// One value in a row: a number (dates in milliseconds since 1970), text,
/// or nothing (unknown).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum Cell {
    /// A number.
    Number(i64),
    /// Text.
    Text(String),
    /// Unknown.
    None,
}

/// The columns of a view's rows, made once per property (counts need a
/// pass over the store).
#[derive(Debug, Default)]
pub struct RowColumns {
    made: HashMap<PropertyId, Arc<props::Column>>,
}

impl RowColumns {
    /// The values of `names` for `entry`, in order, as the UI shows them.
    pub fn cells(
        &mut self,
        store: &Store,
        entry: EntryId,
        names: &[PropertyId],
        runs: Option<&RunValues>,
    ) -> Vec<Cell> {
        self.values(store, entry, names, runs)
            .into_iter()
            .zip(names)
            .map(|(v, &p)| cell(p, v))
            .collect()
    }

    /// The raw values of `names` for `entry`, in order (dates as FILETIME).
    pub fn values(
        &mut self,
        store: &Store,
        entry: EntryId,
        names: &[PropertyId],
        runs: Option<&RunValues>,
    ) -> Vec<props::Value> {
        names
            .iter()
            .map(|&p| match runs.filter(|r| r.has(p)) {
                Some(r) => r.value(p, entry),
                None if is_extra(p) => props::Value::Unknown,
                None => {
                    let column = self.made.entry(p).or_insert_with(|| {
                        Arc::new(
                            props::Column::new(store, p, &CancelToken::never())
                                .expect("a token that is never cancelled"),
                        )
                    });
                    column.value(store, entry)
                }
            })
            .collect()
    }
}

fn cell(p: PropertyId, value: props::Value) -> Cell {
    match value {
        props::Value::Unknown => Cell::None,
        props::Value::Text(t) => Cell::Text(t),
        props::Value::Number(n) => {
            if props::info(p).kind == PropertyKind::Date {
                Cell::Number(filetime_to_unix_ms(n))
            } else {
                Cell::Number(i64::try_from(n).unwrap_or(i64::MAX))
            }
        }
    }
}

/// Property ids for column names (unknown names are left out).
pub fn property_ids(names: &[String]) -> Vec<PropertyId> {
    names.iter().filter_map(|n| props::lookup(n)).collect()
}

/// A column the UI can show.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ColumnInfo {
    /// The name the UI sends (`date-created`).
    pub name: String,
    /// The header text (`Date Created`).
    pub title: String,
    /// How values are shown: `text`, `number`, `size`, `date`, `duration`,
    /// `attributes`, `fixed`, `bytes`, `dimensions`.
    pub kind: String,
    /// True when Glass Finder has values for it (indexed, computed or from
    /// the run history); the others are unknown until gathering (M3.7).
    pub available: bool,
    /// One of Everything's core columns (COL-001), listed first.
    pub core: bool,
}

/// Everything's core columns (COL-001), in the order of its Add Columns
/// dialog.
pub const CORE: &[&str] = &[
    "name",
    "path",
    "size",
    "extension",
    "type",
    "date-modified",
    "date-created",
    "date-accessed",
    "attributes",
    "date-recently-changed",
    "run-count",
    "date-run",
    "file-list-filename",
];

/// Every column: the core ones first, then the catalog by title.
pub fn all_columns() -> Vec<ColumnInfo> {
    let info = |name: &str, p: PropertyId, core: bool| {
        let i = props::info(p);
        let kind = if p == ids::ATTRIBUTES {
            "attributes".to_owned()
        } else {
            format!("{:?}", i.kind).to_lowercase()
        };
        let kind = match kind.as_str() {
            k if k.starts_with("fixed") => "fixed".to_owned(),
            "none" => "text".to_owned(),
            _ => kind,
        };
        ColumnInfo {
            name: name.to_owned(),
            title: title_of(i.name),
            kind,
            available: !matches!(props::source(p), props::Source::NotIndexed) || is_extra(p),
            core,
        }
    };
    let mut out: Vec<ColumnInfo> = CORE
        .iter()
        .filter_map(|n| props::lookup(n).map(|p| info(n, p, true)))
        .collect();
    let mut rest: Vec<ColumnInfo> = props::all()
        .iter()
        .filter(|i| !CORE.contains(&i.name))
        .map(|i| info(i.name, i.id, false))
        .collect();
    rest.sort_by(|a, b| a.title.cmp(&b.title));
    out.extend(rest);
    // The Path column is the folder path (Everything's `path` property is
    // the full path's folder).
    if let Some(p) = out.iter_mut().find(|c| c.name == "path") {
        p.kind = "text".to_owned();
    }
    out
}

/// `date-created` → `Date Created`.
pub fn title_of(name: &str) -> String {
    name.split('-')
        .map(|w| {
            let mut c = w.chars();
            match c.next() {
                Some(f) => f.to_uppercase().chain(c).collect::<String>(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_become_keys() {
        assert_eq!(sort_key("name"), Some(SortKey::Column(SortColumn::Name)));
        assert_eq!(
            sort_key("dateModified"),
            Some(SortKey::Column(SortColumn::DateModified))
        );
        assert_eq!(
            sort_key("Extension"),
            Some(SortKey::Property(ids::EXTENSION))
        );
        assert_eq!(
            sort_key("run-count"),
            Some(SortKey::Property(ids::RUN_COUNT))
        );
        assert_eq!(sort_key("no such column"), None);
        let spec = sort_spec(&[("size", true), ("", false), ("name", false)], false);
        assert_eq!(
            spec.keys,
            [
                (SortKey::Column(SortColumn::Size), true),
                (SortKey::Column(SortColumn::Name), false)
            ]
        );
        assert!(uses_runs(&sort_spec(
            &[("name", false), ("date-run", true)],
            false
        )));
    }

    #[test]
    fn the_column_list_starts_with_the_core_columns() {
        let all = all_columns();
        let names: Vec<&str> = all
            .iter()
            .take(CORE.len())
            .map(|c| c.name.as_str())
            .collect();
        assert_eq!(names, CORE);
        let get = |n: &str| all.iter().find(|c| c.name == n).unwrap();
        assert_eq!(get("date-created").title, "Date Created");
        assert_eq!(get("date-created").kind, "date");
        assert_eq!(get("size").kind, "size");
        assert_eq!(get("attributes").kind, "attributes");
        assert!(get("run-count").available);
        assert!(get("type").available);
        assert!(!get("width").available);
        assert!(all.len() > 400);
    }

    #[test]
    fn views_sort_by_any_column_and_rows_carry_values() {
        use crate::core::{Core, SearchRequest};
        use gf_engine::index::store::{Kind, Meta, Name};
        let mut s = Store::default();
        let c = s
            .insert_root(Name::new("C:").unwrap(), &Meta::UNKNOWN)
            .unwrap();
        for (n, size) in [("b.txt", 5), ("a.pdf", 9), ("c.txt", 7)] {
            let meta = Meta {
                size,
                ..Meta::UNKNOWN
            };
            s.insert(c, Name::new(n).unwrap(), Kind::File, &meta)
                .unwrap();
        }
        let core = Core::new();
        core.install(s, false);
        let req = SearchRequest {
            text: ".".into(),
            sort: "extension".into(),
            descending: true,
            secondary_sort: "size".into(),
            ..SearchRequest::default()
        };
        let r = core.search(&req);
        let cols = [
            "extension".to_owned(),
            "type".to_owned(),
            "run-count".to_owned(),
        ];
        let rows = core.rows_with(r.view_id, 0, 10, &cols).rows;
        let names: Vec<&str> = rows.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["b.txt", "c.txt", "a.pdf"]);
        assert_eq!(
            rows[2].values,
            [
                Cell::Text("pdf".into()),
                Cell::Text("PDF File".into()),
                Cell::None
            ]
        );
        // Run count descending: the most-run first, never-run last.
        core.record_run(r.view_id, 2).unwrap();
        let req = SearchRequest {
            text: ".".into(),
            sort: "run-count".into(),
            descending: true,
            ..SearchRequest::default()
        };
        let r = core.search(&req);
        let rows = core.rows_with(r.view_id, 0, 10, &cols).rows;
        assert_eq!(rows[0].name, "a.pdf");
        assert_eq!(rows[0].values[2], Cell::Number(1));
        // Sizes of the selection, or of every row.
        let all = core.selection_summary(r.view_id, &[], false).unwrap();
        assert_eq!((all.count, all.files, all.size), (3, 3, 21));
        let two = core.selection_summary(r.view_id, &[(1, 2)], false).unwrap();
        assert_eq!(two.count, 2);
        assert!(core.selection_summary(r.view_id + 1, &[], false).is_none());
        // Type-ahead finds names by prefix from a row on, wrapping around.
        assert_eq!(
            core.find_row(r.view_id, "C.", 0),
            Some(rows.iter().position(|x| x.name == "c.txt").unwrap() as u64)
        );
        assert_eq!(core.find_row(r.view_id, "a", 2), Some(0));
        assert_eq!(core.find_row(r.view_id, "zz", 0), None);
        // Export of the rows with the shown columns (ACT-018).
        let mut csv = Vec::new();
        core.export(
            r.view_id,
            &[(0, 0)],
            &["name".into(), "size".into()],
            gf_engine::efu::ExportFormat::Csv,
            &mut csv,
        )
        .unwrap()
        .unwrap();
        let csv = String::from_utf8(csv).unwrap();
        assert!(csv.starts_with("\u{feff}Name,Size\r\n"), "{csv}");
        assert_eq!(csv.lines().count(), 2, "{csv}");
        let paths = core.paths(r.view_id, &[(0, 2)], 2).unwrap();
        assert_eq!(paths.len(), 2);
        assert!(!paths[0].1);
    }
}
