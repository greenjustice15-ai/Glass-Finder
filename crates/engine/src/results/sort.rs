//! Sort data (M1.4): the orders of a store content, kept current through a
//! delta while the store changes.
//!
//! # Orders
//!
//! [`SortIndex::build`] computes, for one store content, the live ids in
//! name, path, size and date-modified order, and each entry's name rank.
//! Sorting a result set then never compares strings: a large set filters the
//! precomputed order through its bitset (linear, parallel), a small one sorts
//! its ids by a rank key. About 20 bytes per entry (12 without the size and
//! date columns).
//!
//! The orders are total, so every sort is deterministic:
//!
//! - **Name**: folders before files, then Everything's collation
//!   ([`collate`](super::collate), D-018), then the folder path
//!   (Everything's default "Name, then Path", PARITY SORT-002), then the
//!   exact bytes, then the id.
//! - **Path**: the folder path, compared folder name by folder name (each in
//!   name order, a folder before what is below it), then the name.
//! - **Size, date modified**: the value (unknown last), then the name order.
//!
//! # Delta
//!
//! While a live store changes, its [`ChangeLog`] marks every entry that may
//! have moved in an order (inserted, deleted, renamed, moved, new size or
//! date, folder sizes above a changed file). [`SortIndex::updated`] keeps the
//! orders of the last build (the base) for the unmarked entries and sorts
//! only the marked live ones, per column, by comparing their values (the
//! delta). An entry whose size or date changed but that was not inserted,
//! renamed or moved keeps its place in the name and path orders, so it is in
//! the delta of the size and date orders only. A sort filters the base order
//! without the marked entries and inserts the delta's entries with a
//! galloping search. When the delta grows past
//! [`delta_limit`], [`SortIndex::rebased`] merges it into a new base in
//! linear time. Renaming or moving a folder that existed at the base moves
//! everything below it in path order; the log then says `restructured` and
//! the sort data is built again.

use super::collate::{collate, collation_key};
use crate::index::store::{EntryId, NO_PARENT, Store};
use crate::query::ResultSet;
use rayon::prelude::*;
use std::cmp::Ordering;
use std::sync::Arc;

/// A column results can be sorted by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SortColumn {
    /// The name, then the folder path.
    #[default]
    Name,
    /// The folder path, then the name.
    Path,
    /// The size (folders: the folder size), then the name.
    Size,
    /// Date modified, then the name.
    DateModified,
}

impl SortColumn {
    /// Every column.
    pub const ALL: [Self; 4] = [Self::Name, Self::Path, Self::Size, Self::DateModified];
}

/// Most entries a delta holds before the sort data is rebased: 4096 plus
/// 1/256 of the entries (about 12 000 for two million). Each sort pays a
/// binary search per delta entry; a rebase costs one linear pass.
pub fn delta_limit(entries: usize) -> usize {
    4096 + entries / 256
}

/// Results smaller than `universe / SPARSE` sort their ids by a rank key;
/// larger ones filter the precomputed order.
const SPARSE: usize = 32;

/// The orders built for one store content.
#[derive(Debug)]
struct Base {
    generation: u64,
    universe: usize,
    /// Live ids in name order.
    name_order: Vec<u32>,
    /// Position in `name_order` per id; `u32::MAX` for tombstones.
    name_rank: Vec<u32>,
    /// Live ids in path order.
    path_order: Vec<u32>,
    /// Live ids in size order; `None` without a size column (name order).
    size_order: Option<Vec<u32>>,
    /// Live ids in date-modified order; `None` without that column.
    date_order: Option<Vec<u32>>,
}

impl Base {
    fn order(&self, column: SortColumn) -> &[u32] {
        match column {
            SortColumn::Name => &self.name_order,
            SortColumn::Path => &self.path_order,
            SortColumn::Size => self.size_order.as_deref().unwrap_or(&self.name_order),
            SortColumn::DateModified => self.date_order.as_deref().unwrap_or(&self.name_order),
        }
    }

    fn heap_bytes(&self) -> usize {
        let opt = |v: &Option<Vec<u32>>| v.as_ref().map_or(0, Vec::capacity);
        (self.name_order.capacity()
            + self.name_rank.capacity()
            + self.path_order.capacity()
            + opt(&self.size_order)
            + opt(&self.date_order))
            * 4
    }
}

/// The entries changed since the base, sorted per column.
#[derive(Debug)]
struct Delta {
    /// Ids that may have moved in every order (inserted, deleted, renamed,
    /// moved; bit `id % 64` of word `id / 64`), left out of every base order.
    /// Ids from the base's universe up are placed too.
    placed: Vec<u64>,
    /// Ids whose size or date changed, left out of the size and date orders.
    value: Vec<u64>,
    /// The live ids left out of each column's base order, sorted, per column
    /// in [`SortColumn::ALL`] order.
    sorted: [Vec<u32>; 4],
}

impl Delta {
    fn sorted(&self, column: SortColumn) -> &[u32] {
        &self.sorted[column as usize]
    }

    /// The bitsets of the ids left out of `column`'s base order.
    fn left_out(&self, column: SortColumn) -> [&[u64]; 2] {
        match column {
            SortColumn::Name | SortColumn::Path => [&self.placed, &[]],
            SortColumn::Size | SortColumn::DateModified => [&self.placed, &self.value],
        }
    }

    fn heap_bytes(&self) -> usize {
        (self.placed.capacity() + self.value.capacity()) * 8
            + self.sorted.iter().map(Vec::capacity).sum::<usize>() * 4
    }
}

/// True if bit `id` is set in `words`.
fn bit(words: &[u64], id: u32) -> bool {
    words
        .get(id as usize / 64)
        .is_some_and(|w| w & (1 << (id % 64)) != 0)
}

/// The ids whose bit is set in `words`, ascending.
fn ids_of(words: &[u64]) -> impl Iterator<Item = u32> + '_ {
    words.iter().enumerate().flat_map(|(w, &word)| {
        let mut word = word;
        std::iter::from_fn(move || {
            (word != 0).then(|| {
                let bit = word.trailing_zeros();
                word &= word - 1;
                (w * 64) as u32 + bit
            })
        })
    })
}

/// Sort data for one store content: the base orders plus a delta. Cheap to
/// clone (shared).
#[derive(Clone, Debug)]
pub struct SortIndex {
    generation: u64,
    universe: usize,
    base: Arc<Base>,
    delta: Option<Arc<Delta>>,
}

/// The saved form of sort data (snapshot sections).
#[derive(Debug, Default)]
pub(crate) struct SortParts {
    pub name_order: Vec<u32>,
    pub name_rank: Vec<u32>,
    pub path_order: Vec<u32>,
    pub size_order: Option<Vec<u32>>,
    pub date_order: Option<Vec<u32>>,
}

impl SortIndex {
    /// Builds the sort data for `store` (parallel; about 0.4 s for two
    /// million entries on a desktop CPU, see BENCHMARKS.md). The names are
    /// sorted once by their collation keys and ranked; the orders are then
    /// sorts of integer keys.
    pub fn build(store: &Store) -> Self {
        let n = store.len();
        let parents = store.parents();
        let folder = |id: u32| store.is_folder(EntryId::new(id));

        // Every comparison below is of integers: the names are ranked once.
        let NameRanks { collated, exact } = NameRanks::build(store);

        // Folder path ranks: a depth-first walk over the folders, children in
        // name order, numbers each folder in path order (a folder before
        // everything below it). Sibling folders never share a name byte for
        // byte, so their order is (collation, bytes, id): the exact rank.
        let mut by_parent: Vec<(u32, u32, u32)> = store
            .iter()
            .map(EntryId::as_u32)
            .filter(|&f| folder(f))
            .map(|f| (parents[f as usize], exact[f as usize], f))
            .collect();
        by_parent.par_sort_unstable();
        let mut folder_rank = vec![u32::MAX; n];
        let mut next = 0u32;
        let mut stack: Vec<u32> = Vec::new();
        let children = |p: u32| {
            let lo = by_parent.partition_point(|f| f.0 < p);
            let hi = by_parent.partition_point(|f| f.0 <= p);
            &by_parent[lo..hi]
        };
        // Roots have parent NO_PARENT, the largest value, so they sort last.
        stack.extend(children(NO_PARENT).iter().rev().map(|f| f.2));
        while let Some(f) = stack.pop() {
            folder_rank[f as usize] = next;
            next += 1;
            stack.extend(children(f).iter().rev().map(|c| c.2));
        }
        drop(by_parent);
        // The folder path's position: 0 for roots (no folder path), else the
        // parent's rank plus one.
        let parent_key = |id: u32| {
            let p = parents[id as usize];
            if p == NO_PARENT {
                0
            } else {
                folder_rank[p as usize] + 1
            }
        };

        // Name order: folders first, the collation, the folder path, the
        // bytes (the exact rank among names equal in the collation), the id.
        let live: Vec<u32> = store.iter().map(EntryId::as_u32).collect();
        let mut keyed: Vec<(u64, u64, u32)> = live
            .par_iter()
            .map(|&id| {
                let i = id as usize;
                let first = (u64::from(!folder(id)) << 32) | u64::from(collated[i]);
                let then = (u64::from(parent_key(id)) << 32) | u64::from(exact[i]);
                (first, then, id)
            })
            .collect();
        keyed.par_sort_unstable();
        let name_order: Vec<u32> = keyed.par_iter().map(|k| k.2).collect();
        drop(keyed);
        let mut name_rank = vec![u32::MAX; n];
        for (rank, &id) in name_order.iter().enumerate() {
            name_rank[id as usize] = rank as u32;
        }

        // Path order: the folder path, then the name among the siblings
        // (files and folders mixed): collation, bytes, id.
        let mut keyed: Vec<(u64, u32)> = live
            .par_iter()
            .map(|&id| {
                let k = (u64::from(parent_key(id)) << 32) | u64::from(exact[id as usize]);
                (k, id)
            })
            .collect();
        drop(live);
        keyed.par_sort_unstable();
        let path_order: Vec<u32> = keyed.par_iter().map(|k| k.1).collect();
        drop((keyed, collated, exact, folder_rank));

        let (size_order, date_order) = rayon::join(
            || store.size_column().map(|col| value_order(&name_order, col)),
            || {
                store
                    .date_modified_column()
                    .map(|col| value_order(&name_order, col))
            },
        );
        Self::from_base(Base {
            generation: store.generation(),
            universe: n,
            name_order,
            name_rank,
            path_order,
            size_order,
            date_order,
        })
    }

    fn from_base(base: Base) -> Self {
        Self {
            generation: base.generation,
            universe: base.universe,
            base: Arc::new(base),
            delta: None,
        }
    }

    /// The saved form. Only for sort data without a delta (see
    /// [`SortIndex::rebased`]).
    pub(crate) fn parts(&self) -> SortPartsRef<'_> {
        debug_assert!(self.delta.is_none(), "parts of sort data with a delta");
        let b = &self.base;
        SortPartsRef {
            name_order: &b.name_order,
            name_rank: &b.name_rank,
            path_order: &b.path_order,
            size_order: b.size_order.as_deref(),
            date_order: b.date_order.as_deref(),
        }
    }

    /// Sort data from its saved form for `store`. `None` when the parts cannot
    /// belong to it (lengths, ids or ranks out of range, an order missing for
    /// a column the store has), so a damaged file never yields sort data that
    /// panics. The orders themselves are not checked.
    pub(crate) fn from_parts(store: &Store, parts: SortParts) -> Option<Self> {
        let n = store.len();
        let live = store.live_count();
        let ids_ok = |v: &[u32]| v.len() == live && v.iter().all(|&id| (id as usize) < n);
        let opt_ok = |v: &Option<Vec<u32>>, present: bool| match v {
            Some(v) => present && ids_ok(v),
            None => !present,
        };
        let ranks_ok = parts.name_rank.len() == n
            && parts
                .name_rank
                .iter()
                .all(|&r| r == u32::MAX || (r as usize) < live);
        let ok = ids_ok(&parts.name_order)
            && ids_ok(&parts.path_order)
            && ranks_ok
            && opt_ok(&parts.size_order, store.size_column().is_some())
            && opt_ok(&parts.date_order, store.date_modified_column().is_some());
        ok.then(|| {
            Self::from_base(Base {
                generation: store.generation(),
                universe: n,
                name_order: parts.name_order,
                name_rank: parts.name_rank,
                path_order: parts.path_order,
                size_order: parts.size_order,
                date_order: parts.date_order,
            })
        })
    }

    /// This sort data for `store`, a changed copy of the store it was built
    /// for (the base) whose [`ChangeLog`](crate::index::store::ChangeLog)
    /// started at that content: the base orders plus the changed entries
    /// sorted as a delta. Costs a sort of the changed entries. `None` when
    /// that is not possible: no change log, a log from another baseline, or a
    /// restructured store; build the sort data again then.
    pub fn updated(&self, store: &Store) -> Option<Self> {
        let log = store.changes()?;
        if log.restructured()
            || log.base_generation() != self.base.generation
            || log.base_len() != self.base.universe
        {
            return None;
        }
        if log.count() == 0 {
            return Some(Self {
                generation: store.generation(),
                universe: store.len(),
                base: self.base.clone(),
                delta: None,
            });
        }
        let live = |id: &u32| (*id as usize) < store.len() && store.is_live(EntryId::new(*id));
        let placed: Vec<u32> = ids_of(log.placed_words()).filter(live).collect();
        let mut valued: Vec<u32> = ids_of(log.value_words())
            .filter(|&id| !log.is_placed(id))
            .filter(live)
            .collect();
        valued.extend_from_slice(&placed);
        let sorted = SortColumn::ALL.map(|column| {
            let mut ids = match column {
                SortColumn::Name | SortColumn::Path => placed.clone(),
                SortColumn::Size | SortColumn::DateModified => valued.clone(),
            };
            ids.par_sort_unstable_by(|&a, &b| cmp_entries(store, column, a, b));
            ids
        });
        Some(Self {
            generation: store.generation(),
            universe: store.len(),
            base: self.base.clone(),
            delta: Some(Arc::new(Delta {
                placed: log.placed_words().to_vec(),
                value: log.value_words().to_vec(),
                sorted,
            })),
        })
    }

    /// The same sort data with the delta merged into a new base (linear).
    ///
    /// # Panics
    ///
    /// In debug builds, when this sort data belongs to another store content
    /// than `store`.
    pub fn rebased(&self, store: &Store) -> Self {
        debug_assert!(self.is_current(store), "sort index of another store");
        if self.delta.is_none() {
            return self.clone();
        }
        let (name_order, path_order) = rayon::join(
            || self.all(store, SortColumn::Name),
            || self.all(store, SortColumn::Path),
        );
        let mut name_rank = vec![u32::MAX; store.len()];
        for (rank, &id) in name_order.iter().enumerate() {
            name_rank[id as usize] = rank as u32;
        }
        // The value orders break ties by the new name ranks instead of
        // comparing names.
        let by_value = |column: SortColumn, col: &[u64]| {
            self.merged(column, |a, b| {
                col[a as usize]
                    .cmp(&col[b as usize])
                    .then(name_rank[a as usize].cmp(&name_rank[b as usize]))
            })
        };
        let (size_order, date_order) = rayon::join(
            || {
                store
                    .size_column()
                    .map(|col| by_value(SortColumn::Size, col))
            },
            || {
                store
                    .date_modified_column()
                    .map(|col| by_value(SortColumn::DateModified, col))
            },
        );
        Self::from_base(Base {
            generation: store.generation(),
            universe: store.len(),
            name_order,
            name_rank,
            path_order,
            size_order,
            date_order,
        })
    }

    /// Entries in the delta (0 without one).
    pub fn delta_len(&self) -> usize {
        self.delta
            .as_ref()
            .map_or(0, |d| d.sorted.iter().map(Vec::len).max().unwrap_or(0))
    }

    /// True if this sort data was built for exactly this store content.
    pub fn is_current(&self, store: &Store) -> bool {
        self.generation == store.generation() && self.universe == store.len()
    }

    /// Heap bytes held (the base is shared between clones and updates).
    pub fn heap_bytes(&self) -> usize {
        self.base.heap_bytes() + self.delta.as_ref().map_or(0, |d| d.heap_bytes())
    }

    /// The bitsets of the ids `column`'s base order does not describe.
    fn left_out(&self, column: SortColumn) -> [&[u64]; 2] {
        self.delta
            .as_ref()
            .map_or([&[], &[]], |d| d.left_out(column))
    }

    /// The live ids in ascending `column` order.
    pub fn all(&self, store: &Store, column: SortColumn) -> Vec<u32> {
        self.merged(column, |a, b| cmp_entries(store, column, a, b))
    }

    /// The live ids in ascending `column` order, `cmp` comparing them in
    /// that order.
    fn merged(&self, column: SortColumn, cmp: impl Fn(u32, u32) -> Ordering) -> Vec<u32> {
        let order = self.base.order(column);
        match &self.delta {
            None => order.to_vec(),
            Some(d) => merge(
                filter(order, None, d.left_out(column)),
                d.sorted(column),
                cmp,
            ),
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
        let left_out = self.left_out(column);
        let sparse = results.len() < self.universe / SPARSE;
        let base = &self.base;
        // The path order is always filtered: a rank lookup for small sets
        // would need one more column per entry.
        let ids = if column == SortColumn::Path || !sparse {
            filter(base.order(column), Some(results.words()), left_out)
        } else {
            let mut ids: Vec<u32> = results
                .iter()
                .map(EntryId::as_u32)
                .filter(|&id| {
                    (id as usize) < base.universe && !bit(left_out[0], id) && !bit(left_out[1], id)
                })
                .collect();
            let rank = &base.name_rank;
            let value = match column {
                SortColumn::Size => store.size_column(),
                SortColumn::DateModified => store.date_modified_column(),
                SortColumn::Name | SortColumn::Path => None,
            };
            match value {
                Some(col) => ids.sort_unstable_by_key(|&id| (col[id as usize], rank[id as usize])),
                None => ids.sort_unstable_by_key(|&id| rank[id as usize]),
            }
            ids
        };
        match &self.delta {
            None => ids,
            Some(d) => {
                let extra: Vec<u32> = d
                    .sorted(column)
                    .iter()
                    .copied()
                    .filter(|&id| results.contains(EntryId::new(id)))
                    .collect();
                merge(ids, &extra, |a, b| cmp_entries(store, column, a, b))
            }
        }
    }
}

/// Two ranks per entry's name, `u32::MAX` for tombstones: equal ranks for
/// equal names, and rank order is name order.
struct NameRanks {
    /// In [`collate`]'s order (names equal in the collation share a rank).
    collated: Vec<u32>,
    /// In [`cmp_names`]' order (the collation, then the bytes).
    exact: Vec<u32>,
}

impl NameRanks {
    /// Sorts the live names once, by their collation keys
    /// ([`collation_key`]) and bytes. The keys (about a byte per character)
    /// are temporary.
    fn build(store: &Store) -> Self {
        const PIECE: usize = 1 << 14;
        let n = store.len();
        let name = |id: u32| store.name(EntryId::new(id)).as_bytes();
        let live: Vec<u32> = store.iter().map(EntryId::as_u32).collect();
        // The keys of each piece of `live`, back to back, and their ends.
        let pieces: Vec<(Vec<u8>, Vec<u32>)> = live
            .par_chunks(PIECE)
            .map(|chunk| {
                let mut keys = Vec::with_capacity(chunk.len() * 24);
                let mut ends = Vec::with_capacity(chunk.len());
                for &id in chunk {
                    collation_key(name(id), &mut keys);
                    ends.push(keys.len() as u32);
                }
                (keys, ends)
            })
            .collect();
        let key = |pos: u32| {
            let (keys, ends) = &pieces[pos as usize / PIECE];
            let j = pos as usize % PIECE;
            let start = if j == 0 { 0 } else { ends[j - 1] as usize };
            &keys[start..ends[j] as usize]
        };
        // (the key's first 8 bytes, the position in `live`), so most
        // comparisons are of integers.
        let mut order: Vec<(u64, u32)> = (0..live.len() as u32)
            .into_par_iter()
            .map(|pos| {
                let k = key(pos);
                let mut head = [0u8; 8];
                let len = k.len().min(8);
                head[..len].copy_from_slice(&k[..len]);
                (u64::from_be_bytes(head), pos)
            })
            .collect();
        let bytes = |pos: u32| name(live[pos as usize]);
        order.par_sort_unstable_by(|x, y| {
            x.0.cmp(&y.0)
                .then_with(|| key(x.1).cmp(key(y.1)))
                .then_with(|| bytes(x.1).cmp(bytes(y.1)))
        });
        // Per place in `order`: 2 when the key differs from the previous
        // one, 1 when only the bytes do.
        let steps: Vec<u8> = (0..order.len())
            .into_par_iter()
            .map(|i| {
                let Some(prev) = i.checked_sub(1).map(|p| order[p]) else {
                    return 0;
                };
                let cur = order[i];
                if prev.0 != cur.0 || key(prev.1) != key(cur.1) {
                    2
                } else {
                    u8::from(bytes(prev.1) != bytes(cur.1))
                }
            })
            .collect();
        drop(pieces);
        let mut collated = vec![u32::MAX; n];
        let mut exact = vec![u32::MAX; n];
        let (mut c, mut e) = (0u32, 0u32);
        for (&(_, pos), &step) in order.iter().zip(&steps) {
            c += u32::from(step == 2);
            e += u32::from(step != 0);
            let id = live[pos as usize] as usize;
            collated[id] = c;
            exact[id] = e;
        }
        Self { collated, exact }
    }
}

/// The borrowed saved form of sort data.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct SortPartsRef<'a> {
    pub name_order: &'a [u32],
    pub name_rank: &'a [u32],
    pub path_order: &'a [u32],
    pub size_order: Option<&'a [u32]>,
    pub date_order: Option<&'a [u32]>,
}

/// The live ids ordered by `(value, name rank)`: the values are gathered in
/// name order and sorted as contiguous `(value, rank)` keys.
fn value_order(name_order: &[u32], col: &[u64]) -> Vec<u32> {
    let mut keyed: Vec<(u64, u32)> = name_order
        .par_iter()
        .enumerate()
        .map(|(rank, &id)| (col[id as usize], rank as u32))
        .collect();
    keyed.par_sort_unstable();
    keyed
        .par_iter()
        .map(|&(_, rank)| name_order[rank as usize])
        .collect()
}

/// The ids of `order` that are in `results` (all, if `None`) and in neither
/// bitset of `left_out`, in `order`'s order.
fn filter(order: &[u32], results: Option<&[u64]>, left_out: [&[u64]; 2]) -> Vec<u32> {
    const PIECE: usize = 1 << 16;
    let parts: Vec<Vec<u32>> = order
        .par_chunks(PIECE)
        .map(|chunk| {
            chunk
                .iter()
                .copied()
                .filter(|&id| {
                    results.is_none_or(|r| bit(r, id))
                        && !bit(left_out[0], id)
                        && !bit(left_out[1], id)
                })
                .collect()
        })
        .collect();
    let mut out = Vec::with_capacity(parts.iter().map(Vec::len).sum());
    for p in parts {
        out.extend_from_slice(&p);
    }
    out
}

/// Merges `extra` (sorted by `cmp`) into `base` (sorted by `cmp`). Each extra
/// entry's place is found by a galloping search from the previous one's: a
/// doubling step, then a binary search inside the last step.
fn merge(base: Vec<u32>, extra: &[u32], cmp: impl Fn(u32, u32) -> Ordering) -> Vec<u32> {
    if extra.is_empty() {
        return base;
    }
    let less = |b: u32, e: u32| cmp(b, e) == Ordering::Less;
    let n = base.len();
    let mut out = Vec::with_capacity(n + extra.len());
    let mut lo = 0;
    for &e in extra {
        let mut step = 1;
        while lo + step <= n && less(base[lo + step - 1], e) {
            step *= 2;
        }
        // Everything before `lo + step / 2` is less than `e`; the place is
        // before `lo + step`.
        let start = lo + step / 2;
        let end = (lo + step).min(n);
        let pos = start + base[start..end].partition_point(|&b| less(b, e));
        out.extend_from_slice(&base[lo..pos]);
        out.push(e);
        lo = pos;
    }
    out.extend_from_slice(&base[lo..]);
    out
}

/// Compares two live entries in `column` order (module docs), from the
/// store's current values. Agrees with the orders [`SortIndex::build`]
/// computes.
pub fn cmp_entries(store: &Store, column: SortColumn, a: u32, b: u32) -> Ordering {
    let value =
        |col: Option<&[u64]>| col.map_or(Ordering::Equal, |c| c[a as usize].cmp(&c[b as usize]));
    match column {
        SortColumn::Name => cmp_by_name(store, a, b),
        SortColumn::Path => cmp_folder_paths(store, a, b).then_with(|| cmp_siblings(store, a, b)),
        SortColumn::Size => value(store.size_column()).then_with(|| cmp_by_name(store, a, b)),
        SortColumn::DateModified => {
            value(store.date_modified_column()).then_with(|| cmp_by_name(store, a, b))
        }
    }
}

fn name_of(store: &Store, id: u32) -> &[u8] {
    store.name(EntryId::new(id)).as_bytes()
}

/// Name order: folders first, the collation, the folder path, the bytes,
/// then the id.
fn cmp_by_name(store: &Store, a: u32, b: u32) -> Ordering {
    let (x, y) = (name_of(store, a), name_of(store, b));
    store
        .is_folder(EntryId::new(b))
        .cmp(&store.is_folder(EntryId::new(a)))
        .then_with(|| collate(x, y))
        .then_with(|| cmp_folder_paths(store, a, b))
        .then_with(|| x.cmp(y))
        .then(a.cmp(&b))
}

/// Two entries of one folder (or two path components): the name, then the id.
fn cmp_siblings(store: &Store, a: u32, b: u32) -> Ordering {
    cmp_names(name_of(store, a), name_of(store, b)).then(a.cmp(&b))
}

/// Compares the folder paths of two entries (the chains of folders above
/// them), folder by folder; a path before the longer paths it begins.
fn cmp_folder_paths(store: &Store, a: u32, b: u32) -> Ordering {
    let parents = store.parents();
    let up = |id: u32| parents[id as usize];
    let (mut x, mut y) = (up(a), up(b));
    if x == y {
        return Ordering::Equal;
    }
    let depth = |mut f: u32| {
        let mut d = 0usize;
        while f != NO_PARENT {
            d += 1;
            f = up(f);
        }
        d
    };
    let (mut dx, mut dy) = (depth(x), depth(y));
    while dx > dy {
        x = up(x);
        dx -= 1;
        if x == y {
            return Ordering::Greater;
        }
    }
    while dy > dx {
        y = up(y);
        dy -= 1;
        if x == y {
            return Ordering::Less;
        }
    }
    // Same depth, different folders: climb to the children of the first
    // common folder (or to the roots).
    while up(x) != up(y) {
        x = up(x);
        y = up(y);
    }
    cmp_siblings(store, x, y)
}

/// A total order of names: Everything's collation ([`collate`]), then the
/// exact bytes.
pub fn cmp_names(a: &[u8], b: &[u8]) -> Ordering {
    collate(a, b).then_with(|| a.cmp(b))
}

#[cfg(test)]
mod tests;
