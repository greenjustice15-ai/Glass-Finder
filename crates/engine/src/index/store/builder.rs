//! Bulk loading: [`StoreBuilder`].

use super::{
    ColumnConfig, EntryId, Kind, MAX_ENTRIES, Meta, MetaColumns, NO_PARENT, Name, Store,
    StoreError, flags, push_pool_name,
};
use crate::index::tree::bfs_order;

/// One entry for [`StoreBuilder::add`].
#[derive(Clone, Copy, Debug)]
pub struct BuildEntry<'a> {
    /// Caller's key: an MFT record number, a crawler or file-list counter.
    pub key: u64,
    /// The parent's key; `None` for a volume root.
    pub parent: Option<u64>,
    /// The entry's name.
    pub name: Name<'a>,
    /// File or folder. Roots are always folders.
    pub kind: Kind,
    /// Metadata. A folder's size is ignored: folder sizes are computed.
    pub meta: Meta,
    /// True for a folder that only exists because something below it was
    /// listed (file lists).
    pub reconstructed: bool,
}

/// The NTFS-only data of an entry, for [`StoreBuilder::add_mft`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MftFields {
    /// The MFT record number (NTFS on Windows holds at most 2^32 - 1 files).
    pub record: u32,
    /// The MFT record's sequence number.
    pub sequence: u16,
    /// A further hard-link name of a file already added under another key
    /// ([`flags::HARD_LINK_SECONDARY`](super::flags::HARD_LINK_SECONDARY)).
    pub hard_link_secondary: bool,
}

/// What [`StoreBuilder::build`] did besides building.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BuildReport {
    /// Entries in the store.
    pub entries: usize,
    /// Volume roots in the store.
    pub roots: usize,
    /// Entries added again under a key already seen. The last one wins and
    /// keeps the first one's position among its siblings.
    pub duplicate_keys: usize,
    /// Keys whose parent could not be resolved: the parent key is unknown, is
    /// not a folder, or is the entry itself. Ascending.
    pub orphans: Vec<u64>,
    /// Entries left out in total: orphans, everything below them, and entries
    /// in parent cycles that never reach a root.
    pub dropped: usize,
}

/// Builds a [`Store`] from entries given in any order.
///
/// The store comes out in parent-first breadth-first order: roots first, then
/// level by level, every parent id smaller than its children's ids and each
/// folder's children adjacent, in the order they were added. Names sit in the
/// pool in id order, and folder sizes are computed.
///
/// Cloning is how a crawl builds a partial store while it keeps adding.
#[derive(Clone, Debug)]
pub struct StoreBuilder {
    config: ColumnConfig,
    keys: Vec<u64>,
    parent_keys: Vec<u64>,
    /// `FOLDER`, `ROOT`, `RECONSTRUCTED` and `HARD_LINK_SECONDARY` bits.
    entry_flags: Vec<u16>,
    names: Vec<u8>,
    name_ends: Vec<u32>,
    meta: MetaColumns,
    /// Sequence numbers, once [`StoreBuilder::add_mft`] was called (earlier
    /// entries get 0).
    mft_sequence: Option<Vec<u16>>,
    /// Record numbers, alongside `mft_sequence`.
    mft_record: Option<Vec<u32>>,
}

impl StoreBuilder {
    /// A builder for a store with the given optional columns.
    pub fn new(config: ColumnConfig) -> Self {
        Self::with_capacity(config, 0)
    }

    /// Same, with room for `entries` entries.
    pub fn with_capacity(config: ColumnConfig, entries: usize) -> Self {
        Self {
            config,
            keys: Vec::with_capacity(entries),
            parent_keys: Vec::with_capacity(entries),
            entry_flags: Vec::with_capacity(entries),
            names: Vec::with_capacity(entries * 20),
            name_ends: Vec::with_capacity(entries),
            meta: MetaColumns::new(config, entries),
            mft_sequence: None,
            mft_record: None,
        }
    }

    /// Number of entries added so far (duplicates included).
    pub fn len(&self) -> usize {
        self.keys.len()
    }

    /// True when nothing was added.
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    /// The name of the `seq`-th added entry.
    pub fn added_name(&self, seq: usize) -> Name<'_> {
        let start = if seq == 0 {
            0
        } else {
            self.name_ends[seq - 1] as usize
        };
        Name::from_trusted(&self.names[start..self.name_ends[seq] as usize])
    }

    /// Adds an entry. Only fails when the store would be too large.
    pub fn add(&mut self, entry: BuildEntry<'_>) -> Result<(), StoreError> {
        if self.keys.len() >= MAX_ENTRIES {
            return Err(StoreError::TooManyEntries);
        }
        if self.names.len() + entry.name.len() > u32::MAX as usize {
            return Err(StoreError::NamePoolFull);
        }
        let mut f = match (entry.parent, entry.kind) {
            (None, _) => flags::FOLDER | flags::ROOT,
            (Some(_), Kind::Folder) => flags::FOLDER,
            (Some(_), Kind::File) => 0,
        };
        if entry.reconstructed && f & flags::FOLDER != 0 {
            f |= flags::RECONSTRUCTED;
        }
        self.keys.push(entry.key);
        self.parent_keys.push(entry.parent.unwrap_or(0));
        self.entry_flags.push(f);
        self.names.extend_from_slice(entry.name.as_bytes());
        self.name_ends.push(self.names.len() as u32);
        let mut m = entry.meta.masked(self.config);
        if f & flags::FOLDER != 0 && self.config.size {
            m.size = 0;
        }
        self.meta.push(&m);
        if let Some(col) = &mut self.mft_sequence {
            col.push(0);
        }
        if let Some(col) = &mut self.mft_record {
            col.push(0);
        }
        Ok(())
    }

    /// Adds an entry read from an NTFS volume: like [`StoreBuilder::add`],
    /// plus its record and sequence numbers and hard-link flag. The first
    /// call gives the store its MFT record and sequence columns
    /// ([`Store::mft_record`], [`Store::mft_sequence`]).
    pub fn add_mft(&mut self, entry: BuildEntry<'_>, mft: MftFields) -> Result<(), StoreError> {
        self.add(entry)?;
        let n = self.keys.len();
        let col = self.mft_sequence.get_or_insert_with(|| vec![0; n]);
        col[n - 1] = mft.sequence;
        let col = self.mft_record.get_or_insert_with(|| vec![0; n]);
        col[n - 1] = mft.record;
        if mft.hard_link_secondary {
            self.entry_flags[n - 1] |= flags::HARD_LINK_SECONDARY;
        }
        Ok(())
    }

    /// Resolves parents, drops orphans and emits the store.
    pub fn build(self) -> (Store, BuildReport) {
        let (store, report, _) = self.build_inner(false);
        (store, report)
    }

    /// Like [`StoreBuilder::build`], and also returns every entry's key in id
    /// order (`keys[id]`), so the caller can map its keys (MFT record numbers)
    /// to entry ids.
    pub fn build_with_keys(self) -> (Store, BuildReport, Vec<u64>) {
        let (store, report, keys) = self.build_inner(true);
        (store, report, keys.unwrap_or_default())
    }

    fn build_inner(self, with_keys: bool) -> (Store, BuildReport, Option<Vec<u64>>) {
        let n = self.keys.len();
        let mut report = BuildReport::default();

        // Sort sequence numbers by key; keys already strictly ascending (the
        // common case for generated keys) skip the sort.
        let sorted_input = self.keys.windows(2).all(|w| w[0] < w[1]);
        let by_key: Vec<u32> = if sorted_input {
            (0..n as u32).collect()
        } else {
            let mut v: Vec<u32> = (0..n as u32).collect();
            v.sort_by_key(|&s| (self.keys[s as usize], s));
            v
        };

        // Duplicate keys: the first position survives with the last data.
        // `data[s]` is the sequence number whose data position `s` uses, or
        // `u32::MAX` if position `s` is dropped as a duplicate.
        let mut data: Vec<u32> = (0..n as u32).collect();
        let mut unique_keys: Vec<(u64, u32)> = Vec::with_capacity(n);
        let mut i = 0;
        while i < n {
            let first = by_key[i];
            let key = self.keys[first as usize];
            let mut j = i + 1;
            while j < n && self.keys[by_key[j] as usize] == key {
                data[by_key[j] as usize] = u32::MAX;
                j += 1;
            }
            if j - i > 1 {
                report.duplicate_keys += j - i - 1;
                data[first as usize] = by_key[j - 1];
            }
            unique_keys.push((key, first));
            i = j;
        }

        // Resolve each surviving position's parent to a position.
        let find = |key: u64| -> Option<u32> {
            unique_keys
                .binary_search_by_key(&key, |&(k, _)| k)
                .ok()
                .map(|idx| unique_keys[idx].1)
        };
        let mut parent_pos = vec![NO_PARENT; n];
        let mut roots = Vec::new();
        let mut orphan = vec![false; n];
        for s in 0..n {
            let d = data[s];
            if d == u32::MAX {
                continue;
            }
            let f = self.entry_flags[d as usize];
            if f & flags::ROOT != 0 {
                roots.push(s as u32);
                continue;
            }
            match find(self.parent_keys[d as usize]) {
                Some(p) if p as usize != s => {
                    let pf = self.entry_flags[data[p as usize] as usize];
                    if pf & flags::FOLDER != 0 {
                        parent_pos[s] = p;
                    } else {
                        orphan[s] = true;
                    }
                }
                _ => orphan[s] = true,
            }
        }

        // Children lists by position (counting sort keeps addition order).
        let mut start = vec![0u32; n + 1];
        for &p in &parent_pos {
            if p != NO_PARENT {
                start[p as usize + 1] += 1;
            }
        }
        for k in 0..n {
            start[k + 1] += start[k];
        }
        let mut fill = start.clone();
        let mut list = vec![0u32; start[n] as usize];
        for (s, &p) in parent_pos.iter().enumerate() {
            if p != NO_PARENT {
                list[fill[p as usize] as usize] = s as u32;
                fill[p as usize] += 1;
            }
        }
        let order = bfs_order(&roots, |p, out| {
            out.extend_from_slice(
                &list[start[p as usize] as usize..start[p as usize + 1] as usize],
            );
        });
        drop(fill);

        let surviving = data.iter().filter(|&&d| d != u32::MAX).count();
        report.dropped = surviving - order.len();
        report.orphans = (0..n)
            .filter(|&s| orphan[s])
            .map(|s| self.keys[s])
            .collect();
        report.orphans.sort_unstable();
        report.entries = order.len();
        report.roots = roots.len();

        // Emit the columns in the new order.
        let mut new_id = vec![NO_PARENT; n];
        for (id, &s) in order.iter().enumerate() {
            new_id[s as usize] = id as u32;
        }
        let data_order: Vec<u32> = order.iter().map(|&s| data[s as usize]).collect();
        let keys_by_id = with_keys.then(|| order.iter().map(|&s| self.keys[s as usize]).collect());
        let mut pool = Vec::with_capacity(self.names.len() + order.len() * 2);
        let mut offsets = Vec::with_capacity(order.len());
        let mut parents = Vec::with_capacity(order.len());
        let mut entry_flags = Vec::with_capacity(order.len());
        for (&s, &d) in order.iter().zip(&data_order) {
            let d = d as usize;
            let start = if d == 0 {
                0
            } else {
                self.name_ends[d - 1] as usize
            };
            offsets.push(pool.len() as u32);
            push_pool_name(&mut pool, &self.names[start..self.name_ends[d] as usize]);
            let p = parent_pos[s as usize];
            parents.push(if p == NO_PARENT {
                NO_PARENT
            } else {
                new_id[p as usize]
            });
            entry_flags.push(self.entry_flags[d]);
        }
        let mut meta = self.meta.permute(&data_order);
        meta.shrink_to_fit();
        let mft_sequence = self
            .mft_sequence
            .map(|col| data_order.iter().map(|&d| col[d as usize]).collect());
        let mft_record = self
            .mft_record
            .map(|col| data_order.iter().map(|&d| col[d as usize]).collect());
        let root_ids: Vec<u32> = (0..roots.len() as u32).collect();
        let live = order.len();
        let mut store = Store {
            config: self.config,
            ordered_name_end: pool.len(),
            name_offsets: offsets,
            name_pool: pool,
            parents,
            flags: entry_flags,
            meta,
            mft_sequence,
            mft_record,
            roots: root_ids,
            live,
            names_out_of_order: Vec::new(),
            dead_name_bytes: 0,
            parent_order_breaks: 0,
            children: None,
            changes: None,
            generation: super::next_generation(),
        };
        store.recompute_folder_sizes();
        store.shrink_to_fit();
        debug_assert!(store.iter().all(|e| {
            store
                .parent(e)
                .is_none_or(|p: EntryId| p.as_u32() < e.as_u32())
        }));
        (store, report, keys_by_id)
    }
}
