//! Sorting by any column, with secondary and tertiary keys (M3.4,
//! PARITY SORT-004, SORT-005, SORT-007).
//!
//! A [`SortSpec`] is up to three keys, each a [`SortKey`] and a direction,
//! and whether folders and files are mixed in the name order. A spec of one
//! column with a saved order (name, path, size, date modified) is answered
//! from the [`SortIndex`] as before; any other spec sorts the result ids:
//!
//! - the name and path orders become a rank per entry (one pass over the
//!   order, delta included);
//! - a catalog property becomes its values ([`crate::props::Column`]);
//!   text compares by its collation key ([`super::collation_key`]), so the
//!   order is the name order's;
//! - sizes and dates are read as values, so unknown ones come last;
//! - a property the caller supplies ([`ExtraValues`]: the run count and date
//!   run of the app's run history) is read from it.
//!
//! Unknown values come last in either direction. Ties are broken by the
//! name order, then the id, so every sort is total.

use super::collate::collation_key;
use super::sort::{SortColumn, SortIndex};
use crate::index::store::{EntryId, Store, UNKNOWN_U64};
use crate::props::{self, PropertyId};
use crate::query::{CancelToken, Cancelled, ResultSet};
use rayon::prelude::*;
use std::cmp::Ordering;

/// What a sort key reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SortKey {
    /// A column with a saved order.
    Column(SortColumn),
    /// A property of the catalog (or of [`ExtraValues`]).
    Property(PropertyId),
}

impl From<SortColumn> for SortKey {
    fn from(c: SortColumn) -> Self {
        Self::Column(c)
    }
}

/// How results are sorted.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SortSpec {
    /// The keys, primary first, each with its direction (`true` for
    /// descending). At most three are used.
    pub keys: Vec<(SortKey, bool)>,
    /// Mix folders and files in the name order (`sort_mix`); by default
    /// folders come first (D-052).
    pub mix: bool,
}

impl SortSpec {
    /// One column, one direction, folders first.
    pub fn column(column: impl Into<SortKey>, descending: bool) -> Self {
        Self {
            keys: vec![(column.into(), descending)],
            mix: false,
        }
    }

    /// Adds a key after the ones there are (at most three).
    #[must_use]
    pub fn then(mut self, key: impl Into<SortKey>, descending: bool) -> Self {
        if self.keys.len() < 3 {
            self.keys.push((key.into(), descending));
        }
        self
    }

    /// The primary key and direction (name ascending for an empty spec).
    pub fn primary(&self) -> (SortKey, bool) {
        self.keys
            .first()
            .copied()
            .unwrap_or((SortKey::Column(SortColumn::Name), false))
    }

    /// The saved order that answers this spec alone, with its direction.
    pub(crate) fn fast(&self) -> Option<(SortColumn, bool)> {
        match self.keys.as_slice() {
            [] => Some((SortColumn::Name, false)),
            [(SortKey::Column(c), d)] if !(self.mix && *c == SortColumn::Name) => Some((*c, *d)),
            _ => None,
        }
    }
}

/// Property values the caller keeps outside the store (the run history).
pub trait ExtraValues: Sync {
    /// True when this supplies `property`'s values.
    fn has(&self, property: PropertyId) -> bool;
    /// The value of `property` for `entry`.
    fn value(&self, property: PropertyId, entry: EntryId) -> props::Value;
}

/// No values outside the store.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoExtra;

impl ExtraValues for NoExtra {
    fn has(&self, _: PropertyId) -> bool {
        false
    }
    fn value(&self, _: PropertyId, _: EntryId) -> props::Value {
        props::Value::Unknown
    }
}

/// The caller's values, for [`super::SortedResults::with_spec`].
pub type Extra<'a> = &'a dyn ExtraValues;

/// Numbers or texts from a value per position.
fn values_of(ids: &[u32], numeric: bool, value: impl Fn(EntryId) -> props::Value + Sync) -> Values {
    if numeric {
        Values::Numbers(
            ids.par_iter()
                .map(|&id| match value(EntryId::new(id)) {
                    props::Value::Number(n) => Some(n),
                    _ => None,
                })
                .collect(),
        )
    } else {
        Values::Texts(
            ids.par_iter()
                .map(|&id| match value(EntryId::new(id)) {
                    props::Value::Text(t) => Some(text_key(t.as_bytes())),
                    props::Value::Number(n) => Some((n.to_be_bytes().into(), Box::default())),
                    props::Value::Unknown => None,
                })
                .collect(),
        )
    }
}

/// One key's values for the ids being sorted.
enum Values {
    /// A rank per position (from a saved order).
    Ranks(Vec<u32>),
    /// A number per position; `None` is unknown.
    Numbers(Vec<Option<u64>>),
    /// A collation key and the text per position (the name order:
    /// [`super::cmp_names`]); `None` is unknown.
    Texts(Vec<Option<TextKey>>),
}

impl Values {
    /// Compares positions `a` and `b` (ids `x` and `y`); unknown last in
    /// both directions.
    fn cmp(&self, a: usize, b: usize, descending: bool) -> Ordering {
        let dir = |o: Ordering| if descending { o.reverse() } else { o };
        match self {
            Self::Ranks(r) => dir(r[a].cmp(&r[b])),
            Self::Numbers(v) => cmp_known(&v[a], &v[b], dir),
            Self::Texts(v) => cmp_known(&v[a], &v[b], dir),
        }
    }
}

fn cmp_known<T: Ord>(a: &Option<T>, b: &Option<T>, dir: impl Fn(Ordering) -> Ordering) -> Ordering {
    match (a, b) {
        (Some(a), Some(b)) => dir(a.cmp(b)),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

/// A text's collation key, then its bytes.
type TextKey = (Box<[u8]>, Box<[u8]>);

fn text_key(text: &[u8]) -> TextKey {
    let mut key = Vec::with_capacity(text.len() + 4);
    collation_key(text, &mut key);
    (key.into(), text.into())
}

/// The rank of each of `ids` in a saved order. A small result set is sorted
/// by the order (the saved ranks of its entries); a large one, or every
/// entry, reads the whole order once.
fn ranks(
    store: &Store,
    index: &SortIndex,
    column: SortColumn,
    ids: &[u32],
    results: Option<&ResultSet>,
) -> Vec<u32> {
    match results {
        Some(r) if r.len() < store.len() / 32 => {
            let order = index.sort(store, r, column);
            let rank: std::collections::HashMap<u32, u32> = order
                .iter()
                .enumerate()
                .map(|(i, &id)| (id, i as u32))
                .collect();
            ids.iter()
                .map(|id| rank.get(id).copied().unwrap_or(u32::MAX))
                .collect()
        }
        _ => {
            let order = index.all(store, column);
            let mut rank = vec![u32::MAX; store.len()];
            for (i, &id) in order.iter().enumerate() {
                rank[id as usize] = i as u32;
            }
            ids.par_iter().map(|&id| rank[id as usize]).collect()
        }
    }
}

/// Sorts `ids` (live entries of `store`) by `spec`, in display order.
///
/// # Errors
///
/// [`Cancelled`] when `cancel` fires between the steps.
pub(crate) fn sort_ids(
    store: &Store,
    index: &SortIndex,
    results: Option<&ResultSet>,
    mut ids: Vec<u32>,
    spec: &SortSpec,
    extra: Extra<'_>,
    cancel: &CancelToken,
) -> Result<Vec<u32>, Cancelled> {
    let check = || {
        if cancel.is_cancelled() {
            Err(Cancelled)
        } else {
            Ok(())
        }
    };
    let mut keys: Vec<(Values, bool)> = Vec::with_capacity(3);
    for &(key, descending) in spec.keys.iter().take(3) {
        check()?;
        let values = match key {
            SortKey::Column(SortColumn::Name) if spec.mix => Values::Texts(
                ids.par_iter()
                    .map(|&id| Some(text_key(store.name(EntryId::new(id)).as_bytes())))
                    .collect(),
            ),
            // Values, not ranks, so unknown sizes and dates come last.
            SortKey::Column(SortColumn::Size) => Values::Numbers(
                ids.par_iter()
                    .map(|&id| store.size(EntryId::new(id)).filter(|&v| v != UNKNOWN_U64))
                    .collect(),
            ),
            SortKey::Column(SortColumn::DateModified) => Values::Numbers(
                ids.par_iter()
                    .map(|&id| {
                        store
                            .date_modified(EntryId::new(id))
                            .filter(|&v| v != UNKNOWN_U64)
                    })
                    .collect(),
            ),
            SortKey::Column(c) => Values::Ranks(ranks(store, index, c, &ids, results)),
            SortKey::Property(p) => {
                let numeric = props::info(p).kind.is_numeric() || column_is_number(p);
                if extra.has(p) {
                    values_of(&ids, numeric, |e| extra.value(p, e))
                } else {
                    let column = props::Column::new(store, p, cancel)?;
                    values_of(&ids, numeric, |e| column.value(store, e))
                }
            }
        };
        keys.push((values, descending));
    }
    check()?;
    let reuse = spec
        .keys
        .iter()
        .zip(&keys)
        .find_map(|((k, _), (v, _))| match (k, v) {
            (SortKey::Column(SortColumn::Name), Values::Ranks(r)) => Some(r.as_slice()),
            _ => None,
        });
    let own;
    let name = match reuse {
        Some(r) => r,
        None => {
            own = ranks(store, index, SortColumn::Name, &ids, results);
            own.as_slice()
        }
    };
    let mut order: Vec<u32> = (0..ids.len() as u32).collect();
    let cmp = |&a: &u32, &b: &u32| {
        let (pa, pb) = (a as usize, b as usize);
        let (x, y) = (ids[pa], ids[pb]);
        keys.iter()
            .map(|(v, d)| v.cmp(pa, pb, *d))
            .find(|o| o.is_ne())
            .unwrap_or(Ordering::Equal)
            .then_with(|| name[pa].cmp(&name[pb]))
            .then(x.cmp(&y))
    };
    if order.len() > 4096 {
        order.par_sort_unstable_by(cmp);
    } else {
        order.sort_unstable_by(cmp);
    }
    check()?;
    let sorted: Vec<u32> = order.iter().map(|&p| ids[p as usize]).collect();
    ids.clear();
    Ok(sorted)
}

/// Properties whose catalog kind is not numeric but whose values are numbers
/// in Glass Finder (attributes).
fn column_is_number(p: PropertyId) -> bool {
    matches!(
        props::source(p),
        props::Source::Attributes | props::Source::Number(_)
    )
}

/// The live ids of `results`, or every live entry.
pub(crate) fn result_ids(store: &Store, results: Option<&ResultSet>) -> Vec<u32> {
    match results {
        Some(r) => r.to_ids(),
        None => (0..store.len() as u32)
            .filter(|&i| store.is_live(EntryId::new(i)))
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::store::{Kind, Meta, Name};
    use crate::props::ids;
    use crate::results::SortedResults;

    fn meta(size: u64, created: u64) -> Meta {
        Meta {
            size,
            date_modified: 1,
            date_created: created,
            ..Meta::UNKNOWN
        }
    }

    /// C:\docs (folder), C:\b.txt, C:\a.pdf, C:\c.txt, C:\A.TXT, C:\zz (folder), C:\noext
    fn store() -> Store {
        let mut s = Store::default();
        let n = |t| Name::new(t).unwrap();
        let c = s.insert_root(n("C:"), &Meta::UNKNOWN).unwrap();
        s.insert(c, n("docs"), Kind::Folder, &meta(0, 9)).unwrap();
        s.insert(c, n("b.txt"), Kind::File, &meta(30, 3)).unwrap();
        s.insert(c, n("a.pdf"), Kind::File, &meta(10, 2)).unwrap();
        s.insert(c, n("c.txt"), Kind::File, &meta(10, UNKNOWN_U64))
            .unwrap();
        s.insert(c, n("A.TXT"), Kind::File, &meta(30, 1)).unwrap();
        s.insert(c, n("zz"), Kind::Folder, &meta(0, 8)).unwrap();
        s.insert(c, n("noext"), Kind::File, &meta(UNKNOWN_U64, 4))
            .unwrap();
        s
    }

    fn names(store: &Store, spec: &SortSpec, extra: Extra<'_>) -> Vec<String> {
        let index = SortIndex::build(store);
        let s = SortedResults::with_spec(store, &index, None, spec, extra, &CancelToken::never())
            .unwrap();
        s.rows(store, 0, usize::MAX)
            .into_iter()
            .map(|r| r.name)
            .filter(|n| n != "C:")
            .collect()
    }

    const NONE: NoExtra = NoExtra;

    /// Run counts: b.txt 5, zz 2.
    struct Runs<'a>(&'a Store);

    impl ExtraValues for Runs<'_> {
        fn has(&self, p: PropertyId) -> bool {
            p == ids::RUN_COUNT
        }
        fn value(&self, p: PropertyId, id: EntryId) -> props::Value {
            assert_eq!(p, ids::RUN_COUNT);
            match self.0.name(id).to_string().as_str() {
                "b.txt" => props::Value::Number(5),
                "zz" => props::Value::Number(2),
                _ => props::Value::Unknown,
            }
        }
    }

    #[test]
    fn one_saved_column_reads_its_order() {
        let s = store();
        let spec = SortSpec::column(SortColumn::Name, false);
        assert_eq!(
            names(&s, &spec, &NONE),
            ["docs", "zz", "a.pdf", "A.TXT", "b.txt", "c.txt", "noext"]
        );
        let spec = SortSpec::column(SortColumn::Name, true);
        assert_eq!(names(&s, &spec, &NONE)[0], "noext");
    }

    #[test]
    fn secondary_and_tertiary_keys() {
        let s = store();
        // Extension, then size descending, then name.
        let spec = SortSpec::column(SortKey::Property(ids::EXTENSION), false)
            .then(SortColumn::Size, true)
            .then(SortColumn::Name, false);
        assert_eq!(
            names(&s, &spec, &NONE),
            ["docs", "zz", "noext", "a.pdf", "A.TXT", "b.txt", "c.txt"]
        );
        // Size, then name descending: equal sizes in reverse name order.
        let spec = SortSpec::column(SortColumn::Size, false).then(SortColumn::Name, true);
        assert_eq!(
            names(&s, &spec, &NONE),
            ["zz", "docs", "c.txt", "a.pdf", "b.txt", "A.TXT", "noext"]
        );
    }

    #[test]
    fn unknown_values_come_last_in_both_directions() {
        let s = store();
        for key in [SortKey::Property(ids::SIZE), SortColumn::Size.into()] {
            let spec = SortSpec::column(key, false).then(SortColumn::Path, false);
            let asc = names(&s, &spec, &NONE);
            assert_eq!(asc.last().map(String::as_str), Some("noext"));
            assert_eq!(&asc[..2], ["docs", "zz"]);
            let spec = SortSpec::column(key, true).then(SortColumn::Path, false);
            let desc = names(&s, &spec, &NONE);
            assert_eq!(desc.last().map(String::as_str), Some("noext"));
            assert_eq!(&desc[..2], ["A.TXT", "b.txt"]);
        }
    }

    #[test]
    fn extra_keys_and_mixed_folders() {
        let s = store();
        let spec = SortSpec::column(SortKey::Property(ids::RUN_COUNT), true);
        let got = names(&s, &spec, &Runs(&s));
        assert_eq!(&got[..3], ["b.txt", "zz", "docs"]);
        let spec = SortSpec {
            keys: vec![(SortColumn::Name.into(), false)],
            mix: true,
        };
        assert_eq!(
            names(&s, &spec, &NONE),
            ["a.pdf", "A.TXT", "b.txt", "c.txt", "docs", "noext", "zz"]
        );
    }

    #[test]
    fn a_cancelled_sort_returns_nothing() {
        let s = store();
        let index = SortIndex::build(&s);
        let epoch = crate::query::SearchEpoch::new();
        let token = epoch.begin();
        epoch.cancel_all();
        let spec = SortSpec::column(SortKey::Property(ids::EXTENSION), false);
        assert!(SortedResults::with_spec(&s, &index, None, &spec, &NONE, &token).is_err());
    }
}
