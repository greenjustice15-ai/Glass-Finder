//! Result sets and search cancellation.

use crate::index::store::{EntryId, Store};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// The entries a search found: a bitset over entry ids (bit `i` = id `i`),
/// iterated in ascending id order. M1.4 sorts it.
#[derive(Clone, PartialEq, Eq)]
pub struct ResultSet {
    words: Vec<u64>,
    len: usize,
    universe: usize,
    generation: u64,
}

impl ResultSet {
    pub(crate) fn from_words(words: Vec<u64>, universe: usize, generation: u64) -> Self {
        debug_assert_eq!(words.len(), universe.div_ceil(64));
        let len = words.iter().map(|w| w.count_ones() as usize).sum();
        Self {
            words,
            len,
            universe,
            generation,
        }
    }

    /// Number of results.
    pub fn len(&self) -> usize {
        self.len
    }

    /// True if nothing matched.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Ids the set ranges over: `store.len()` when the search ran.
    pub fn universe(&self) -> usize {
        self.universe
    }

    /// The store generation the search ran on ([`Store::generation`]).
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// True if this set was computed on exactly this store content.
    pub fn is_current(&self, store: &Store) -> bool {
        self.generation == store.generation() && self.universe == store.len()
    }

    /// True if the entry is a result.
    pub fn contains(&self, id: EntryId) -> bool {
        let i = id.index();
        i < self.universe && self.words[i / 64] & (1 << (i % 64)) != 0
    }

    /// The results in ascending id order.
    pub fn iter(&self) -> impl Iterator<Item = EntryId> + '_ {
        self.words.iter().enumerate().flat_map(|(wi, &w)| {
            let mut w = w;
            std::iter::from_fn(move || {
                if w == 0 {
                    return None;
                }
                let b = w.trailing_zeros();
                w &= w - 1;
                Some(EntryId::new((wi * 64) as u32 + b))
            })
        })
    }

    /// The result ids, ascending.
    pub fn to_ids(&self) -> Vec<u32> {
        let mut out = Vec::with_capacity(self.len);
        out.extend(self.iter().map(EntryId::as_u32));
        out
    }

    /// The bitset words (bit `i % 64` of word `i / 64` is id `i`).
    pub fn words(&self) -> &[u64] {
        &self.words
    }
}

impl std::fmt::Debug for ResultSet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ResultSet")
            .field("len", &self.len)
            .field("universe", &self.universe)
            .field("generation", &self.generation)
            .finish()
    }
}

/// Search epochs: each new search bumps the counter, which cancels every
/// search started before it (ARCHITECTURE 3.3, "Cancellation").
#[derive(Clone, Debug, Default)]
pub struct SearchEpoch(Arc<AtomicU64>);

impl SearchEpoch {
    /// A new counter.
    pub fn new() -> Self {
        Self::default()
    }

    /// Starts a search: bumps the epoch (cancelling older searches) and
    /// returns the new search's token.
    pub fn begin(&self) -> CancelToken {
        let mine = self.0.fetch_add(1, Ordering::AcqRel) + 1;
        CancelToken {
            epoch: Some(self.0.clone()),
            mine,
        }
    }

    /// Cancels the running search without starting another.
    pub fn cancel_all(&self) {
        self.0.fetch_add(1, Ordering::AcqRel);
    }
}

/// Tells a search whether it is stale. Workers check it between chunks.
#[derive(Clone, Debug)]
pub struct CancelToken {
    epoch: Option<Arc<AtomicU64>>,
    mine: u64,
}

impl CancelToken {
    /// A token that is never cancelled.
    pub fn never() -> Self {
        Self {
            epoch: None,
            mine: 0,
        }
    }

    /// True once a newer search has begun on the same epoch.
    pub fn is_cancelled(&self) -> bool {
        self.epoch
            .as_ref()
            .is_some_and(|e| e.load(Ordering::Acquire) != self.mine)
    }
}

/// The search was cancelled: no results, not even partial ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cancelled;

impl std::fmt::Display for Cancelled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("search cancelled")
    }
}

impl std::error::Error for Cancelled {}
