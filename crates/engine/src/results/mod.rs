//! Sorted results, row windows and highlighting (M1.4).
//!
//! - [`SortIndex`] ([`sort`](self::sort)): the sort orders of a store content,
//!   kept current through a delta while a live store changes.
//! - [`SortedResults`]: a sorted result list and [`SortedResults::rows`], the
//!   `get_rows(start, count)` of ARCHITECTURE 3.3.
//! - [`Highlighter`]: the ranges of matched text in the rows a window shows.

mod collate;
mod highlight;
mod sort;
mod spec;

pub use collate::{collate, collation_key};
pub use highlight::{Highlighter, MAX_HIGHLIGHT, Range16, markup};
pub(crate) use sort::SortParts;
pub use sort::{SortColumn, SortIndex, cmp_names, delta_limit};
pub use spec::{Extra, ExtraValues, NoExtra, SortKey, SortSpec};

use crate::index::store::{EntryId, Store, UNKNOWN_U64};
use crate::query::{CancelToken, Cancelled, ResultSet};

/// One row of the results list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// The entry.
    pub id: u32,
    /// The name (unpaired surrogates shown as U+FFFD).
    pub name: String,
    /// The folder the entry is in (empty for a volume root).
    pub path: String,
    /// True for folders.
    pub folder: bool,
    /// Size in bytes; for folders the folder size. `None` if unknown.
    pub size: Option<u64>,
    /// Date modified as a FILETIME. `None` if unknown.
    pub date_modified: Option<u64>,
    /// Matched text in `name` (UTF-16 ranges, sorted, not overlapping).
    pub name_highlights: Vec<Range16>,
    /// Matched text in `path`.
    pub path_highlights: Vec<Range16>,
}

/// A sorted result list.
#[derive(Clone, Debug, Default)]
pub struct SortedResults {
    ids: Vec<u32>,
    column: SortColumn,
    descending: bool,
}

impl SortedResults {
    /// Sorts `results` by `column`.
    pub fn new(
        store: &Store,
        index: &SortIndex,
        results: &ResultSet,
        column: SortColumn,
        descending: bool,
    ) -> Self {
        Self {
            ids: index.sort(store, results, column),
            column,
            descending,
        }
    }

    /// Every live entry, sorted by `column` (the empty search).
    pub fn everything(
        store: &Store,
        index: &SortIndex,
        column: SortColumn,
        descending: bool,
    ) -> Self {
        Self {
            ids: index.all(store, column),
            column,
            descending,
        }
    }

    /// Sorts `results` (every live entry for `None`) by `spec`. A spec of one
    /// column with a saved order reads that order; any other sorts the ids
    /// (`extra` supplies the properties it has).
    ///
    /// # Errors
    ///
    /// [`Cancelled`] when `cancel` fires while a key is read or the ids sorted.
    pub fn with_spec(
        store: &Store,
        index: &SortIndex,
        results: Option<&ResultSet>,
        spec: &SortSpec,
        extra: Extra<'_>,
        cancel: &CancelToken,
    ) -> Result<Self, Cancelled> {
        if let Some((column, descending)) = spec.fast() {
            return Ok(match results {
                Some(r) => Self::new(store, index, r, column, descending),
                None => Self::everything(store, index, column, descending),
            });
        }
        let ids = spec::result_ids(store, results);
        let ids = spec::sort_ids(store, index, results, ids, spec, extra, cancel)?;
        let column = match spec.primary().0 {
            SortKey::Column(c) => c,
            _ => SortColumn::Name,
        };
        Ok(Self {
            ids,
            column,
            descending: false,
        })
    }

    /// Number of results.
    pub fn len(&self) -> usize {
        self.ids.len()
    }

    /// True if there are no results.
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    /// The sort column.
    pub fn column(&self) -> SortColumn {
        self.column
    }

    /// True for descending order.
    pub fn descending(&self) -> bool {
        self.descending
    }

    /// The entry shown at row `i`.
    pub fn id_at(&self, i: usize) -> Option<EntryId> {
        let n = self.ids.len();
        if i >= n {
            return None;
        }
        let k = if self.descending { n - 1 - i } else { i };
        Some(EntryId::new(self.ids[k]))
    }

    /// The rows showing entries for which `wanted` is true, with the entries,
    /// in row order. One pass over the results.
    pub fn rows_where(&self, mut wanted: impl FnMut(EntryId) -> bool) -> Vec<(usize, EntryId)> {
        (0..self.ids.len())
            .filter_map(|i| self.id_at(i).map(|id| (i, id)))
            .filter(|&(_, id)| wanted(id))
            .collect()
    }

    /// Up to `count` rows starting at row `start`, without highlights.
    pub fn rows(&self, store: &Store, start: usize, count: usize) -> Vec<Row> {
        self.rows_highlighted(store, start, count, None)
    }

    /// Up to `count` rows starting at row `start`, with the matched text
    /// `highlighter` finds.
    pub fn rows_highlighted(
        &self,
        store: &Store,
        start: usize,
        count: usize,
        highlighter: Option<&Highlighter>,
    ) -> Vec<Row> {
        let end = start.saturating_add(count).min(self.ids.len());
        let mut buf = Vec::with_capacity(256);
        (start..end)
            .filter_map(|i| self.id_at(i))
            .map(|id| {
                buf.clear();
                store.path_into(id, &mut buf);
                let name = store.name(id).to_string_lossy().into_owned();
                let path = String::from_utf8_lossy(&buf).into_owned();
                let (name_highlights, path_highlights) = highlighter
                    .map(|h| h.highlight(&name, &path))
                    .unwrap_or_default();
                Row {
                    id: id.as_u32(),
                    name,
                    path,
                    folder: store.is_folder(id),
                    size: store.size(id).filter(|&s| s != UNKNOWN_U64),
                    date_modified: store.date_modified(id).filter(|&d| d != UNKNOWN_U64),
                    name_highlights,
                    path_highlights,
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::store::{Kind, Meta, Name};
    use crate::query::{Query, SearchOptions};

    #[test]
    fn rows_carry_path_size_date_and_highlights() {
        let mut s = Store::default();
        let n = |t| Name::new(t).unwrap();
        let c = s.insert_root(n("C:"), &Meta::UNKNOWN).unwrap();
        let a = s.insert(c, n("A"), Kind::Folder, &Meta::UNKNOWN).unwrap();
        let meta = Meta {
            size: 20,
            date_modified: 2,
            ..Meta::UNKNOWN
        };
        s.insert(a, n("beta.txt"), Kind::File, &meta).unwrap();
        s.insert(a, n("gamma"), Kind::File, &Meta::UNKNOWN).unwrap();
        let index = SortIndex::build(&s);
        let all = SortedResults::everything(&s, &index, SortColumn::Name, false);
        assert_eq!(all.len(), 4);
        let rows = all.rows(&s, 0, 3);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].name, "A");
        assert_eq!(rows[0].path, "C:");
        assert!(rows[0].folder);
        assert_eq!(rows[0].size, Some(20));
        // Folders first (D-018).
        assert_eq!(rows[1].name, "C:");
        assert_eq!(rows[2].name, "beta.txt");
        assert_eq!(rows[2].path, "C:\\A");
        assert_eq!(rows[2].date_modified, Some(2));
        assert!(rows[2].name_highlights.is_empty());
        let gamma = &all.rows(&s, 3, 5)[0];
        assert_eq!(gamma.name, "gamma");
        assert_eq!(gamma.size, None);
        assert!(all.rows(&s, 50, 5).is_empty());

        let h = Highlighter::new(&Query::parse("a", &SearchOptions::default()));
        let rows = all.rows_highlighted(&s, 0, 4, Some(&h));
        assert_eq!(rows[0].name_highlights, [[0, 1]]);
        assert_eq!(rows[2].name_highlights, [[3, 4]]);
        assert_eq!(rows[3].name_highlights, [[1, 2], [4, 5]]);
        assert!(rows[2].path_highlights.is_empty());
    }
}
