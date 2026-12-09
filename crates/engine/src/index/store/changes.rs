//! Change tracking for sort data (M1.4): which entries changed in a way that
//! can move them in a sort order since a baseline.
//!
//! Sort data (`results::SortIndex`) is built for one store content. While a
//! live store changes, the sort data keeps its orders for the entries that did
//! not change and sorts only the changed ones on each query (a delta). For
//! that it needs to know, cheaply and exactly, which entries changed: this
//! log, kept by the store's own mutations so that no caller can forget one
//! (folder sizes above a changed file included). Two bits per entry:
//!
//! - **placed**: the entry may have moved in the name and path orders, and so
//!   in every order: inserted, deleted, renamed or moved;
//! - **value**: its size (folder sizes included) or date modified changed,
//!   which moves it only in the size and date orders.
//!
//! Not marked: other dates, attributes and the MFT columns, which no sort
//! reads.
//!
//! A change that moves entries the log does not mark sets
//! [`ChangeLog::restructured`]: renaming or moving a folder that existed at the
//! baseline (everything below it moves in path order, and in name order among
//! equal names) and a compaction (ids change). Sort data must then be built
//! again.

/// The change log of a store since its baseline. See the module docs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChangeLog {
    base_len: usize,
    base_generation: u64,
    placed: Bits,
    value: Bits,
    restructured: bool,
}

/// A bitset over entry ids that counts its set bits.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Bits {
    words: Vec<u64>,
    count: usize,
}

impl Bits {
    fn set(&mut self, id: u32) {
        let w = id as usize / 64;
        if w >= self.words.len() {
            self.words.resize(w + 1, 0);
        }
        let bit = 1 << (id % 64);
        if self.words[w] & bit == 0 {
            self.words[w] |= bit;
            self.count += 1;
        }
    }

    fn get(&self, id: u32) -> bool {
        self.words
            .get(id as usize / 64)
            .is_some_and(|w| w & (1 << (id % 64)) != 0)
    }
}

impl ChangeLog {
    pub(crate) fn new(base_len: usize, base_generation: u64) -> Self {
        Self {
            base_len,
            base_generation,
            ..Self::default()
        }
    }

    /// The store's entry count at the baseline. Ids from this one up were
    /// inserted since and are always marked placed.
    pub fn base_len(&self) -> usize {
        self.base_len
    }

    /// The store's generation at the baseline: sort data built for that
    /// content (same generation) can take the log as its delta.
    pub fn base_generation(&self) -> u64 {
        self.base_generation
    }

    /// Number of marks (an entry marked both ways counts twice).
    pub fn count(&self) -> usize {
        self.placed.count + self.value.count
    }

    /// True if a change moved entries in a way the log cannot describe
    /// (module docs): sort data must be built again.
    pub fn restructured(&self) -> bool {
        self.restructured
    }

    /// True if `id` may have moved in every order.
    pub fn is_placed(&self, id: u32) -> bool {
        self.placed.get(id)
    }

    /// True if `id`'s size or date modified changed.
    pub fn is_value(&self, id: u32) -> bool {
        self.value.get(id)
    }

    /// The placed marks as a bitset over ids (bit `id % 64` of word
    /// `id / 64`); words past the end are zero.
    pub fn placed_words(&self) -> &[u64] {
        &self.placed.words
    }

    /// The value marks as a bitset over ids.
    pub fn value_words(&self) -> &[u64] {
        &self.value.words
    }

    /// Heap bytes held.
    pub fn heap_bytes(&self) -> usize {
        (self.placed.words.capacity() + self.value.words.capacity()) * 8
    }

    pub(crate) fn mark_placed(&mut self, id: u32) {
        self.placed.set(id);
    }

    pub(crate) fn mark_value(&mut self, id: u32) {
        self.value.set(id);
    }

    /// A folder that existed at the baseline was renamed or moved.
    pub(crate) fn folder_restructured(&mut self, id: u32) {
        if (id as usize) < self.base_len {
            self.restructured = true;
        }
    }

    pub(crate) fn set_restructured(&mut self) {
        self.restructured = true;
    }
}
