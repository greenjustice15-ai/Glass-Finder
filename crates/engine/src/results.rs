//! Sorted results and row windows: the part of M1.4 the Phase 2 app needs.
//!
//! - [`SortIndex`]: per-store sort data built once after an index build: the
//!   live ids in name order and in path order, and each entry's name rank.
//!   Sorting a result set by name or path then never compares strings: a
//!   small set sorts its ids by rank, a large one filters the precomputed
//!   order through the result bitset (linear, parallel).
//! - Size and date modified sort the name-ordered results again by that
//!   column with a stable parallel sort, so ties stay in name order.
//! - [`SortedResults`]: a sorted result list and [`SortedResults::rows`],
//!   the `get_rows(start, count)` of ARCHITECTURE 3.3.
//!
//! Name order (interim until PARITY D-018 is decided with the oracle):
//! case-insensitive (ASCII fast path, Unicode lowercase otherwise), then the
//! exact bytes, then the id. Path order is Everything's "Path" column: the
//! folder path compared folder name by folder name in that name order, then
//! the name.
//!
//! The full M1.4 (rank columns kept current through a delta, secondary keys,
//! more columns, highlighting) comes later. A `SortIndex` describes one store
//! content; after a change, build a new one.

use crate::index::store::{EntryId, NO_PARENT, Store, UNKNOWN_U64};
use crate::query::ResultSet;
use rayon::prelude::*;
use std::cmp::Ordering;

/// A column results can be sorted by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SortColumn {
    /// The name.
    #[default]
    Name,
    /// The folder path, then the name.
    Path,
    /// The size (folders: the folder size), then the name.
    Size,
    /// Date modified, then the name.
    DateModified,
}

/// Sort data for one store content. About 12 bytes per entry.
#[derive(Clone, Debug)]
pub struct SortIndex {
    generation: u64,
    universe: usize,
    /// Live ids in name order.
    name_order: Vec<u32>,
    /// Position in `name_order` per id; `u32::MAX` for tombstones.
    name_rank: Vec<u32>,
    /// Live ids in path order.
    path_order: Vec<u32>,
}

/// Results smaller than `universe / SPARSE` sort their ids by rank; larger
/// ones filter the precomputed order.
const SPARSE: usize = 32;

impl SortIndex {
    /// Builds the sort data for `store` (parallel; about a second for two
    /// million entries on a desktop CPU, see `crawl_measure`).
    pub fn build(store: &Store) -> Self {
        let n = store.len();
        let name = |id: u32| store.name(EntryId::new(id)).as_bytes();

        let mut name_order: Vec<u32> = store.iter().map(EntryId::as_u32).collect();
        name_order.par_sort_unstable_by(|&a, &b| cmp_names(name(a), name(b)).then(a.cmp(&b)));
        let mut name_rank = vec![u32::MAX; n];
        for (rank, &id) in name_order.iter().enumerate() {
            name_rank[id as usize] = rank as u32;
        }

        // Folder path ranks: a depth-first walk over the folders, children in
        // name order, numbers each folder in path order (a folder before
        // everything below it). Children are found by sorting the folders by
        // (parent, name rank) and searching that list per folder.
        let parents = store.parents();
        let mut folders: Vec<(u32, u32, u32)> = store
            .iter()
            .filter(|&id| store.is_folder(id))
            .map(|id| {
                let i = id.as_u32();
                (parents[i as usize], name_rank[i as usize], i)
            })
            .collect();
        folders.par_sort_unstable();
        let mut folder_rank = vec![u32::MAX; n];
        let mut next = 0u32;
        let mut stack: Vec<u32> = Vec::new();
        let children = |p: u32| {
            let lo = folders.partition_point(|f| f.0 < p);
            let hi = folders.partition_point(|f| f.0 <= p);
            &folders[lo..hi]
        };
        // Roots have parent NO_PARENT, the largest value, so they sort last.
        stack.extend(children(NO_PARENT).iter().rev().map(|f| f.2));
        while let Some(f) = stack.pop() {
            folder_rank[f as usize] = next;
            next += 1;
            stack.extend(children(f).iter().rev().map(|c| c.2));
        }

        // Path order: (rank of the parent folder + 1, or 0 for roots), name rank.
        let mut keyed: Vec<(u64, u32)> = store
            .iter()
            .map(|id| {
                let i = id.as_u32();
                let p = parents[i as usize];
                let folder = if p == NO_PARENT {
                    0
                } else {
                    u64::from(folder_rank[p as usize]) + 1
                };
                ((folder << 32) | u64::from(name_rank[i as usize]), i)
            })
            .collect();
        keyed.par_sort_unstable();
        let path_order = keyed.into_iter().map(|(_, id)| id).collect();

        Self {
            generation: store.generation(),
            universe: n,
            name_order,
            name_rank,
            path_order,
        }
    }

    /// The saved form (snapshot, M1.7): name order, name ranks, path order.
    pub(crate) fn parts(&self) -> [&[u32]; 3] {
        [&self.name_order, &self.name_rank, &self.path_order]
    }

    /// Sort data from its saved form for `store`. `None` when the parts cannot
    /// belong to it (lengths, ids or ranks out of range), so a damaged file
    /// never yields sort data that panics.
    pub(crate) fn from_parts(
        store: &Store,
        name_order: Vec<u32>,
        name_rank: Vec<u32>,
        path_order: Vec<u32>,
    ) -> Option<Self> {
        let n = store.len();
        let live = store.live_count();
        let ids_ok = |v: &[u32]| v.len() == live && v.iter().all(|&id| (id as usize) < n);
        let ranks_ok = name_rank.len() == n
            && name_rank
                .iter()
                .all(|&r| r == u32::MAX || (r as usize) < live);
        (ids_ok(&name_order) && ids_ok(&path_order) && ranks_ok).then(|| Self {
            generation: store.generation(),
            universe: n,
            name_order,
            name_rank,
            path_order,
        })
    }

    /// This sort data for `store`, a changed copy of the store it was built
    /// for in which only sizes, dates and attributes changed: no entry was
    /// added, deleted, renamed or moved, so name and path order still hold
    /// (size and date order are computed per call). `None` when the entry
    /// counts show that more changed. The caller vouches for the rest.
    pub fn carried_over(&self, store: &Store) -> Option<Self> {
        (self.universe == store.len() && self.name_order.len() == store.live_count()).then(|| {
            Self {
                generation: store.generation(),
                ..self.clone()
            }
        })
    }

    /// True if this sort data was built for exactly this store content.
    pub fn is_current(&self, store: &Store) -> bool {
        self.generation == store.generation() && self.universe == store.len()
    }

    /// Heap bytes held.
    pub fn heap_bytes(&self) -> usize {
        (self.name_order.capacity() + self.name_rank.capacity() + self.path_order.capacity()) * 4
    }

    /// The live ids in ascending `column` order. `Name` and `Path` are
    /// precomputed; the others are sorted on each call.
    pub fn all(&self, store: &Store, column: SortColumn) -> Vec<u32> {
        match column {
            SortColumn::Name => self.name_order.clone(),
            SortColumn::Path => self.path_order.clone(),
            SortColumn::Size | SortColumn::DateModified => {
                let mut ids = self.name_order.clone();
                sort_by_value(store, &mut ids, column);
                ids
            }
        }
    }

    /// The results in ascending `column` order.
    ///
    /// # Panics
    ///
    /// In debug builds, when `results` or this sort data belongs to another
    /// store content than `store`.
    pub fn sort(&self, store: &Store, results: &ResultSet, column: SortColumn) -> Vec<u32> {
        debug_assert!(self.is_current(store), "sort index of another store");
        debug_assert!(results.is_current(store), "results of another store");
        let sparse = results.len() < self.universe / SPARSE;
        let mut ids = match column {
            // The path order is always filtered: a rank lookup for small sets
            // would need one more column per entry.
            SortColumn::Path => filter(&self.path_order, results),
            _ if sparse => {
                let mut ids = results.to_ids();
                ids.sort_unstable_by_key(|&id| self.name_rank[id as usize]);
                ids
            }
            _ => filter(&self.name_order, results),
        };
        if matches!(column, SortColumn::Size | SortColumn::DateModified) {
            sort_by_value(store, &mut ids, column);
        }
        ids
    }
}

/// The ids of `order` that are in `results`, in `order`'s order.
fn filter(order: &[u32], results: &ResultSet) -> Vec<u32> {
    const PIECE: usize = 1 << 16;
    let words = results.words();
    let parts: Vec<Vec<u32>> = order
        .par_chunks(PIECE)
        .map(|chunk| {
            chunk
                .iter()
                .copied()
                .filter(|&id| words[id as usize / 64] & (1 << (id % 64)) != 0)
                .collect()
        })
        .collect();
    let mut out = Vec::with_capacity(results.len());
    for p in parts {
        out.extend_from_slice(&p);
    }
    out
}

/// Stable sort of name-ordered `ids` by size or date modified; unknown
/// values last.
fn sort_by_value(store: &Store, ids: &mut [u32], column: SortColumn) {
    let col = match column {
        SortColumn::Size => store.size_column(),
        SortColumn::DateModified => store.date_modified_column(),
        SortColumn::Name | SortColumn::Path => return,
    };
    if let Some(col) = col {
        ids.par_sort_by_key(|&id| col[id as usize]);
    }
}

/// Name order: case-insensitive, then the exact bytes.
pub fn cmp_names(a: &[u8], b: &[u8]) -> Ordering {
    let folded = if a.is_ascii() && b.is_ascii() {
        a.iter()
            .map(u8::to_ascii_lowercase)
            .cmp(b.iter().map(u8::to_ascii_lowercase))
    } else {
        match (std::str::from_utf8(a), std::str::from_utf8(b)) {
            (Ok(x), Ok(y)) => x
                .chars()
                .flat_map(char::to_lowercase)
                .cmp(y.chars().flat_map(char::to_lowercase)),
            _ => a
                .iter()
                .map(u8::to_ascii_lowercase)
                .cmp(b.iter().map(u8::to_ascii_lowercase)),
        }
    };
    folded.then_with(|| a.cmp(b))
}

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

    /// Up to `count` rows starting at row `start`.
    pub fn rows(&self, store: &Store, start: usize, count: usize) -> Vec<Row> {
        let end = start.saturating_add(count).min(self.ids.len());
        let mut buf = Vec::with_capacity(256);
        (start..end)
            .filter_map(|i| self.id_at(i))
            .map(|id| {
                buf.clear();
                store.path_into(id, &mut buf);
                Row {
                    id: id.as_u32(),
                    name: store.name(id).to_string_lossy().into_owned(),
                    path: String::from_utf8_lossy(&buf).into_owned(),
                    folder: store.is_folder(id),
                    size: store.size(id).filter(|&s| s != UNKNOWN_U64),
                    date_modified: store.date_modified(id).filter(|&d| d != UNKNOWN_U64),
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::store::{Kind, Meta, Name};
    use crate::query::{CancelToken, Query, SearchOptions};

    fn meta(size: u64, date: u64) -> Meta {
        Meta {
            size,
            date_modified: date,
            ..Meta::UNKNOWN
        }
    }

    /// C:\b\Zeta.txt, C:\b\alpha.txt, C:\A\beta.txt, C:\A\x\Gamma.txt, D:\delta
    fn store() -> Store {
        let mut s = Store::default();
        let n = |t| Name::new(t).unwrap();
        let c = s.insert_root(n("C:"), &Meta::UNKNOWN).unwrap();
        let d = s.insert_root(n("D:"), &Meta::UNKNOWN).unwrap();
        let b = s.insert(c, n("b"), Kind::Folder, &meta(0, 5)).unwrap();
        let a = s.insert(c, n("A"), Kind::Folder, &meta(0, 6)).unwrap();
        s.insert(b, n("Zeta.txt"), Kind::File, &meta(30, 1))
            .unwrap();
        s.insert(b, n("alpha.txt"), Kind::File, &meta(10, 4))
            .unwrap();
        s.insert(a, n("beta.txt"), Kind::File, &meta(20, 3))
            .unwrap();
        let x = s.insert(a, n("x"), Kind::Folder, &meta(0, 7)).unwrap();
        s.insert(x, n("Gamma.txt"), Kind::File, &meta(UNKNOWN_U64, 2))
            .unwrap();
        s.insert(d, n("delta"), Kind::File, &meta(5, UNKNOWN_U64))
            .unwrap();
        s
    }

    fn names(store: &Store, r: &SortedResults) -> Vec<String> {
        r.rows(store, 0, usize::MAX)
            .into_iter()
            .map(|r| r.name)
            .collect()
    }

    fn sorted(store: &Store, query: &str, column: SortColumn, desc: bool) -> Vec<String> {
        let index = SortIndex::build(store);
        let q = Query::parse(query, &SearchOptions::default());
        let r = q.search(store, &CancelToken::never()).unwrap();
        names(store, &SortedResults::new(store, &index, &r, column, desc))
    }

    #[test]
    fn name_order_ignores_case() {
        let s = store();
        assert_eq!(
            sorted(&s, ".txt", SortColumn::Name, false),
            ["alpha.txt", "beta.txt", "Gamma.txt", "Zeta.txt"]
        );
        assert_eq!(
            sorted(&s, ".txt", SortColumn::Name, true),
            ["Zeta.txt", "Gamma.txt", "beta.txt", "alpha.txt"]
        );
    }

    #[test]
    fn path_order_compares_folder_by_folder() {
        let s = store();
        let index = SortIndex::build(&s);
        let all = SortedResults::everything(&s, &index, SortColumn::Path, false);
        let rows = all.rows(&s, 0, usize::MAX);
        let full: Vec<String> = rows
            .iter()
            .map(|r| {
                if r.path.is_empty() {
                    r.name.clone()
                } else {
                    format!("{}\\{}", r.path, r.name)
                }
            })
            .collect();
        assert_eq!(
            full,
            [
                "C:",
                "D:",
                "C:\\A",
                "C:\\b",
                "C:\\A\\beta.txt",
                "C:\\A\\x",
                "C:\\A\\x\\Gamma.txt",
                "C:\\b\\alpha.txt",
                "C:\\b\\Zeta.txt",
                "D:\\delta",
            ]
        );
    }

    #[test]
    fn sparse_and_dense_name_sorts_agree() {
        let s = store();
        let index = SortIndex::build(&s);
        let q = Query::parse("a", &SearchOptions::default());
        let r = q.search(&s, &CancelToken::never()).unwrap();
        let dense = filter(&index.name_order, &r);
        let mut sparse = r.to_ids();
        sparse.sort_unstable_by_key(|&id| index.name_rank[id as usize]);
        assert_eq!(dense, sparse);
    }

    #[test]
    fn size_and_date_sort_with_unknown_last_and_name_ties() {
        let s = store();
        assert_eq!(
            sorted(&s, ".txt", SortColumn::Size, false),
            ["alpha.txt", "beta.txt", "Zeta.txt", "Gamma.txt"]
        );
        assert_eq!(
            sorted(&s, "file:", SortColumn::DateModified, false),
            ["Zeta.txt", "Gamma.txt", "beta.txt", "alpha.txt", "delta"]
        );
    }

    #[test]
    fn rows_carry_path_size_and_date() {
        let s = store();
        let index = SortIndex::build(&s);
        let all = SortedResults::everything(&s, &index, SortColumn::Name, false);
        assert_eq!(all.len(), 10);
        let rows = all.rows(&s, 0, 3);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].name, "A");
        assert_eq!(rows[0].path, "C:");
        assert!(rows[0].folder);
        assert_eq!(rows[0].size, Some(20));
        let gamma = all
            .rows(&s, 0, 100)
            .into_iter()
            .find(|r| r.name == "Gamma.txt")
            .unwrap();
        assert_eq!(gamma.path, "C:\\A\\x");
        assert_eq!(gamma.size, None);
        assert_eq!(gamma.date_modified, Some(2));
        assert!(all.rows(&s, 9, 5).len() == 1);
        assert!(all.rows(&s, 50, 5).is_empty());
    }

    #[test]
    fn non_ascii_names_fold_case() {
        assert_eq!(
            cmp_names("Äb".as_bytes(), "äa".as_bytes()),
            Ordering::Greater
        );
        assert_eq!(cmp_names(b"ABC", b"abc"), Ordering::Less);
        assert_eq!(cmp_names(b"a", b"B"), Ordering::Less);
    }

    #[test]
    fn sort_data_carries_over_metadata_changes_only() {
        let mut s = store();
        let sort = SortIndex::build(&s);
        let file = s.iter().find(|&id| !s.is_folder(id)).unwrap();
        s.set_size(file, 999).unwrap();
        s.set_date_modified(file, 77).unwrap();
        let kept = sort.carried_over(&s).unwrap();
        assert!(kept.is_current(&s));
        let fresh = SortIndex::build(&s);
        for column in [
            SortColumn::Name,
            SortColumn::Path,
            SortColumn::Size,
            SortColumn::DateModified,
        ] {
            assert_eq!(kept.all(&s, column), fresh.all(&s, column));
        }
        let root = s.roots().next().unwrap();
        s.insert(root, Name::new("new").unwrap(), Kind::File, &Meta::UNKNOWN)
            .unwrap();
        assert!(kept.carried_over(&s).is_none());
        let mut s2 = store();
        s2.delete(file).unwrap();
        assert!(sort.carried_over(&s2).is_none());
    }
}
