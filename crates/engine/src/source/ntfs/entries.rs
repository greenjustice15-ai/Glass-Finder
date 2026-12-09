//! From MFT records to index entries, in bulk and one change at a time.
//!
//! A [`RecordState`] is what one file or folder looks like in the MFT now:
//! its base record merged with its extension records. The scan of a whole
//! volume ([`MftVolume::scan_records`](super::volume::MftVolume::scan_records))
//! produces one per record, and the service (M1.6) produces one for every
//! record the USN journal reports as changed, so the app applies both the same
//! way:
//!
//! - [`NtfsBuilder`] turns the states of a whole scan into a [`Store`] plus a
//!   [`VolumeMap`] from record numbers to entry ids.
//! - [`VolumeMap::apply`] brings the store up to date with one
//!   [`RecordChange`]: a new or changed state, or a record that went away.
//!
//! Rules for what becomes an entry (also in ARCHITECTURE 3.2, "Decisions made
//! in M1.5"): record 5 is the volume root; the other system records (0 to 15)
//! and the entries directly below them (`$Extend`) are left out; a file gets
//! one entry per listed name, the first one primary, the others flagged as
//! hard-link secondaries and keyed `record | link << 48`; a folder keeps its
//! first name only.

use super::FileReference;
use crate::index::store::{
    BuildEntry, BuildReport, ColumnConfig, EntryId, IdMap, Kind, Meta, MftFields, NameBuf, Store,
    StoreBuilder, StoreError,
};
use std::collections::{HashMap, HashSet};

/// Record number of the root folder.
pub const ROOT_RECORD: u64 = 5;

/// Records below this number are NTFS system files.
pub const FIRST_USER_RECORD: u64 = 16;

/// True for system records other than the root.
pub fn is_system_record(record: u64) -> bool {
    record < FIRST_USER_RECORD && record != ROOT_RECORD
}

/// One name of a file: the folder it is in and the name there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkName {
    /// The folder holding the name.
    pub parent: FileReference,
    /// The name.
    pub name: NameBuf,
}

/// A file or folder as the MFT describes it now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordState {
    /// MFT record number of the base record.
    pub record: u64,
    /// Its sequence number.
    pub sequence: u16,
    /// True for a folder.
    pub folder: bool,
    /// Size of the unnamed data stream (0 for folders and files without
    /// one), dates and attributes as Windows shows them.
    pub meta: Meta,
    /// The names it is listed under (no DOS 8.3 names, no repeats), primary
    /// first. Empty when it has none.
    pub names: Vec<LinkName>,
}

impl RecordState {
    /// The names that become entries: all for a file, the first for a folder.
    pub fn listed(&self) -> &[LinkName] {
        if self.folder {
            &self.names[..self.names.len().min(1)]
        } else {
            &self.names
        }
    }
}

/// A change to apply to an index built from a volume.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecordChange {
    /// The record exists (new or changed); this is its state now.
    Upsert(RecordState),
    /// The record was deleted (or reused: then an `Upsert` with the new
    /// sequence number follows). Ignored when the index holds the record
    /// under another sequence number.
    Remove(FileReference),
}

/// Store key of a record's `link`-th name.
pub fn entry_key(record: u64, link: usize) -> u64 {
    (record & FileReference::RECORD_MASK) | ((link as u64) << 48)
}

/// What [`NtfsBuilder::finish`] returns.
#[derive(Debug)]
pub struct NtfsBuild {
    /// The index of the volume.
    pub store: Store,
    /// Record numbers to entry ids.
    pub map: VolumeMap,
    /// What the store builder reported.
    pub report: BuildReport,
    /// Entries whose parent folder is missing (keys), the `$Extend` tree not
    /// counted.
    pub orphans: Vec<u64>,
    /// Entries directly below system records, left out with what is below
    /// them.
    pub below_system: u64,
    /// Further hard-link names added as entries.
    pub hard_link_names: u64,
    /// States without a name (nothing to list).
    pub nameless: u64,
}

/// Builds a store from the states of a whole volume, in any order.
#[derive(Debug)]
pub struct NtfsBuilder {
    builder: StoreBuilder,
    root_name: NameBuf,
    below_system: HashSet<u64>,
    hard_link_names: u64,
    nameless: u64,
}

impl NtfsBuilder {
    /// A builder whose root entry is named `root_name` (for example `C:`),
    /// with room for `capacity` entries.
    pub fn new(root_name: &str, columns: ColumnConfig, capacity: usize) -> Self {
        Self {
            builder: StoreBuilder::with_capacity(columns, capacity),
            root_name: NameBuf::new(root_name)
                .unwrap_or_else(|_| NameBuf::new("?").expect("a one-character name is valid")),
            below_system: HashSet::new(),
            hard_link_names: 0,
            nameless: 0,
        }
    }

    /// Adds one record's entries.
    pub fn add(&mut self, s: &RecordState) {
        let mft = |secondary| MftFields {
            sequence: s.sequence,
            hard_link_secondary: secondary,
        };
        let kind = if s.folder { Kind::Folder } else { Kind::File };
        if s.record == ROOT_RECORD {
            // Only fails past 4 billion entries or a 4 GiB name pool.
            let _ = self.builder.add_mft(
                BuildEntry {
                    key: ROOT_RECORD,
                    parent: None,
                    name: self.root_name.as_name(),
                    kind: Kind::Folder,
                    meta: s.meta,
                    reconstructed: false,
                },
                mft(false),
            );
            return;
        }
        if is_system_record(s.record) {
            return;
        }
        if s.names.is_empty() {
            self.nameless += 1;
            return;
        }
        for (i, n) in s.listed().iter().enumerate() {
            let key = entry_key(s.record, i);
            if is_system_record(n.parent.record) {
                self.below_system.insert(key);
            }
            if i > 0 {
                self.hard_link_names += 1;
            }
            let _ = self.builder.add_mft(
                BuildEntry {
                    key,
                    parent: Some(n.parent.record),
                    name: n.name.as_name(),
                    kind,
                    meta: s.meta,
                    reconstructed: false,
                },
                mft(i > 0),
            );
        }
    }

    /// Builds the store and the record map.
    pub fn finish(self) -> NtfsBuild {
        let (store, report, keys) = self.builder.build_with_keys();
        let orphans = report
            .orphans
            .iter()
            .copied()
            .filter(|k| !self.below_system.contains(k))
            .collect();
        NtfsBuild {
            map: VolumeMap::from_keys(&keys),
            store,
            report,
            orphans,
            below_system: self.below_system.len() as u64,
            hard_link_names: self.hard_link_names,
            nameless: self.nameless,
        }
    }
}

const NONE: u32 = u32::MAX;

/// Counts of what [`VolumeMap::apply`] did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ApplyStats {
    /// Entries added.
    pub inserted: u64,
    /// Entries renamed.
    pub renamed: u64,
    /// Entries moved to another folder.
    pub moved: u64,
    /// Entries whose size, dates or attributes were set.
    pub updated: u64,
    /// Entries deleted (folders with everything below them count once).
    pub deleted: u64,
    /// Names whose parent folder is not in the index; left out.
    pub unresolved: u64,
    /// Changes that did not apply: system records, removals of records the
    /// index holds under another sequence number, refused moves.
    pub ignored: u64,
}

/// Record numbers of one volume to the entries of a store: a dense vector for
/// each record's primary entry (4 bytes per record) and a small table for
/// further hard-link names.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VolumeMap {
    primary: Vec<u32>,
    links: HashMap<u64, Vec<u32>>,
}

impl VolumeMap {
    /// The map for a store whose entry `id` has key `keys[id]` (from
    /// [`StoreBuilder::build_with_keys`]). The root folder is record 5.
    pub fn from_keys(keys: &[u64]) -> Self {
        let mut map = Self::default();
        let max = keys
            .iter()
            .map(|k| k & FileReference::RECORD_MASK)
            .max()
            .unwrap_or(0);
        map.primary = vec![NONE; usize::try_from(max).map_or(0, |m| m + 1)];
        let mut extra: Vec<(u64, u16, u32)> = Vec::new();
        for (id, &k) in keys.iter().enumerate() {
            let record = k & FileReference::RECORD_MASK;
            let link = (k >> 48) as u16;
            if link == 0 {
                map.primary[record as usize] = id as u32;
            } else {
                extra.push((record, link, id as u32));
            }
        }
        extra.sort_unstable();
        for (record, _, id) in extra {
            map.links.entry(record).or_default().push(id);
        }
        map
    }

    /// The record's primary entry, if the store has it live.
    pub fn entry(&self, store: &Store, record: u64) -> Option<EntryId> {
        let id = *usize::try_from(record)
            .ok()
            .and_then(|r| self.primary.get(r))?;
        let id = EntryId::new(id);
        (id.as_u32() != NONE && store.is_live(id)).then_some(id)
    }

    /// All live entries of a record: primary first, then further names.
    pub fn entries(&self, store: &Store, record: u64) -> Vec<EntryId> {
        let mut out: Vec<EntryId> = self.entry(store, record).into_iter().collect();
        if let Some(links) = self.links.get(&record) {
            out.extend(
                links
                    .iter()
                    .map(|&i| EntryId::new(i))
                    .filter(|&id| store.is_live(id)),
            );
        }
        out
    }

    /// Heap bytes held.
    pub fn heap_bytes(&self) -> usize {
        self.primary.capacity() * 4
            + self
                .links
                .values()
                .map(|v| v.capacity() * 4 + 32)
                .sum::<usize>()
    }

    /// Follows a compaction of the store.
    pub fn remap(&mut self, ids: &IdMap) {
        let new = |old: u32| {
            if old == NONE {
                NONE
            } else {
                ids.get(EntryId::new(old)).map_or(NONE, EntryId::as_u32)
            }
        };
        for p in &mut self.primary {
            *p = new(*p);
        }
        for v in self.links.values_mut() {
            for p in v.iter_mut() {
                *p = new(*p);
            }
            v.retain(|&p| p != NONE);
        }
        self.links.retain(|_, v| !v.is_empty());
    }

    fn set(&mut self, record: u64, ids: &[EntryId]) {
        let Ok(r) = usize::try_from(record) else {
            return;
        };
        if r >= self.primary.len() && !ids.is_empty() {
            self.primary.resize(r + 1, NONE);
        }
        if let Some(p) = self.primary.get_mut(r) {
            *p = ids.first().map_or(NONE, |id| id.as_u32());
        }
        if ids.len() > 1 {
            self.links
                .insert(record, ids[1..].iter().map(|id| id.as_u32()).collect());
        } else {
            self.links.remove(&record);
        }
    }

    /// Applies one change to `store`, counting what it did in `stats`.
    pub fn apply(&mut self, store: &mut Store, change: &RecordChange, stats: &mut ApplyStats) {
        match change {
            RecordChange::Remove(r) => {
                let ids = self.entries(store, r.record);
                let Some(&first) = ids.first() else {
                    return;
                };
                if r.record == ROOT_RECORD
                    || store.mft_sequence(first).is_some_and(|s| s != r.sequence)
                {
                    stats.ignored += 1;
                    return;
                }
                for id in ids {
                    remove_entry(store, id, stats);
                }
                self.set(r.record, &[]);
            }
            RecordChange::Upsert(s) => self.upsert(store, s, stats),
        }
    }

    fn upsert(&mut self, store: &mut Store, s: &RecordState, stats: &mut ApplyStats) {
        if s.record == ROOT_RECORD {
            if let Some(root) = self.entry(store, ROOT_RECORD) {
                set_meta(store, root, &s.meta, stats);
            }
            return;
        }
        if is_system_record(s.record) {
            stats.ignored += 1;
            return;
        }
        let mut existing = self.entries(store, s.record);
        // A reused record (new sequence) or a changed kind is a new file.
        if let Some(&first) = existing.first()
            && (store.mft_sequence(first).is_some_and(|q| q != s.sequence)
                || store.is_folder(first) != s.folder)
        {
            for id in existing.drain(..) {
                remove_entry(store, id, stats);
            }
        }
        let kind = if s.folder { Kind::Folder } else { Kind::File };
        let mut kept: Vec<EntryId> = Vec::new();
        let mut reuse = existing.into_iter();
        let mut spare: Vec<EntryId> = Vec::new();
        for n in s.listed() {
            if is_system_record(n.parent.record) {
                continue;
            }
            let parent = self
                .entry(store, n.parent.record)
                .filter(|&p| store.is_folder(p));
            let Some(parent) = parent else {
                stats.unresolved += 1;
                continue;
            };
            let secondary = !kept.is_empty();
            let id = match reuse.next() {
                Some(id) => {
                    if store.parent(id) != Some(parent) {
                        if store.move_entry(id, parent).is_ok() {
                            stats.moved += 1;
                        } else {
                            stats.ignored += 1;
                            spare.push(id);
                            continue;
                        }
                    }
                    if store.name(id).as_bytes() != n.name.as_bytes() {
                        let _ = store.rename(id, n.name.as_name());
                        stats.renamed += 1;
                    }
                    set_meta(store, id, &s.meta, stats);
                    id
                }
                None => match store.insert(parent, n.name.as_name(), kind, &s.meta) {
                    Ok(id) => {
                        stats.inserted += 1;
                        id
                    }
                    Err(_) => {
                        stats.ignored += 1;
                        continue;
                    }
                },
            };
            let _ = store.set_mft_sequence(id, s.sequence);
            if !s.folder {
                let _ = store.set_hard_link_secondary(id, secondary);
            }
            kept.push(id);
        }
        for id in reuse.chain(spare) {
            remove_entry(store, id, stats);
        }
        self.set(s.record, &kept);
    }
}

fn remove_entry(store: &mut Store, id: EntryId, stats: &mut ApplyStats) {
    let r = if store.is_folder(id) {
        store.delete_subtree(id).map(|_| ())
    } else {
        store.delete(id)
    };
    match r {
        Ok(()) => stats.deleted += 1,
        Err(StoreError::Deleted(_)) => {}
        Err(_) => stats.ignored += 1,
    }
}

/// Sets size (files only), dates and attributes where they differ.
fn set_meta(store: &mut Store, id: EntryId, m: &Meta, stats: &mut ApplyStats) {
    let old = store.meta(id);
    let c = store.config();
    let want = m.masked(c);
    let mut changed = false;
    if !store.is_folder(id) && c.size && old.size != want.size {
        let _ = store.set_size(id, want.size);
        changed = true;
    }
    if old.date_modified != want.date_modified {
        let _ = store.set_date_modified(id, want.date_modified);
        changed = true;
    }
    if old.date_created != want.date_created {
        let _ = store.set_date_created(id, want.date_created);
        changed = true;
    }
    if old.date_accessed != want.date_accessed {
        let _ = store.set_date_accessed(id, want.date_accessed);
        changed = true;
    }
    if old.attributes != want.attributes {
        let _ = store.set_attributes(id, want.attributes);
        changed = true;
    }
    if changed {
        stats.updated += 1;
    }
}
