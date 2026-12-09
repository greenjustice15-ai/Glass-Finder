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
//! - [`VolumeMap::from_store`] rebuilds the maps from a store's MFT record
//!   column, after the store was loaded from a snapshot (M1.7).
//!
//! Rules for what becomes an entry (also in ARCHITECTURE 3.2, "Decisions made
//! in M1.5"): record 5 is the volume root; the other system records (0 to 15)
//! and the entries directly below them (`$Extend`) are left out; a file gets
//! one entry per listed name, the first one primary, the others flagged as
//! hard-link secondaries; a folder keeps its
//! first name only. Store keys are `record | link << 48 | volume << 58`
//! ([`entry_key`]), so one store can hold several volumes.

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

/// Bits of a store key: the record number (48), the name's position among
/// the record's names (10: NTFS allows 1024 hard links) and the volume (6).
const LINK_SHIFT: u32 = 48;
const LINK_BITS: u32 = 10;
const VOLUME_SHIFT: u32 = LINK_SHIFT + LINK_BITS;

/// Volumes one [`NtfsBuilder`] can hold.
pub const MAX_VOLUMES: usize = 1 << (64 - VOLUME_SHIFT);

/// Names per record that become entries (the NTFS hard-link limit).
pub const MAX_LINKS: usize = 1 << LINK_BITS;

/// Store key of the `link`-th name of `record` on volume `volume`.
pub fn entry_key(volume: usize, record: u64, link: usize) -> u64 {
    (record & FileReference::RECORD_MASK)
        | ((link as u64 & (MAX_LINKS as u64 - 1)) << LINK_SHIFT)
        | ((volume as u64) << VOLUME_SHIFT)
}

fn key_parts(key: u64) -> (usize, u64, usize) {
    (
        (key >> VOLUME_SHIFT) as usize,
        key & FileReference::RECORD_MASK,
        ((key >> LINK_SHIFT) as usize) & (MAX_LINKS - 1),
    )
}

/// What [`NtfsBuilder::finish`] returns.
#[derive(Debug)]
pub struct NtfsBuild {
    /// The index of the volumes.
    pub store: Store,
    /// Record numbers to entry ids, one map per volume in the order they
    /// were added.
    pub maps: Vec<VolumeMap>,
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

/// Builds one store from the record states of one or more volumes, in any
/// order. Each volume is a root of its own.
#[derive(Debug)]
pub struct NtfsBuilder {
    builder: StoreBuilder,
    roots: Vec<NameBuf>,
    below_system: HashSet<u64>,
    hard_link_names: u64,
    nameless: u64,
}

impl NtfsBuilder {
    /// An empty builder with room for `capacity` entries.
    pub fn new(columns: ColumnConfig, capacity: usize) -> Self {
        Self {
            builder: StoreBuilder::with_capacity(columns, capacity),
            roots: Vec::new(),
            below_system: HashSet::new(),
            hard_link_names: 0,
            nameless: 0,
        }
    }

    /// Adds a volume whose root entry is named `root_name` (for example
    /// `C:`); returns its number for [`NtfsBuilder::add`].
    ///
    /// # Panics
    ///
    /// When more than [`MAX_VOLUMES`] volumes are added.
    pub fn add_volume(&mut self, root_name: &str) -> usize {
        assert!(self.roots.len() < MAX_VOLUMES, "too many volumes");
        self.roots.push(
            NameBuf::new(root_name)
                .unwrap_or_else(|_| NameBuf::new("?").expect("a one-character name is valid")),
        );
        self.roots.len() - 1
    }

    /// Adds one record's entries to volume `volume`.
    ///
    /// # Panics
    ///
    /// When `volume` was not returned by [`NtfsBuilder::add_volume`].
    pub fn add(&mut self, volume: usize, s: &RecordState) {
        let mft = |secondary| MftFields {
            record: record_u32(s.record),
            sequence: s.sequence,
            hard_link_secondary: secondary,
        };
        let kind = if s.folder { Kind::Folder } else { Kind::File };
        if s.record == ROOT_RECORD {
            // Only fails past 4 billion entries or a 4 GiB name pool.
            let _ = self.builder.add_mft(
                BuildEntry {
                    key: entry_key(volume, ROOT_RECORD, 0),
                    parent: None,
                    name: self.roots[volume].as_name(),
                    kind: Kind::Folder,
                    meta: s.meta,
                    reconstructed: false,
                },
                mft(false),
            );
            return;
        }
        assert!(volume < self.roots.len(), "unknown volume");
        if is_system_record(s.record) {
            return;
        }
        if s.names.is_empty() {
            self.nameless += 1;
            return;
        }
        for (i, n) in s.listed().iter().take(MAX_LINKS).enumerate() {
            let key = entry_key(volume, s.record, i);
            if is_system_record(n.parent.record) {
                self.below_system.insert(key);
            }
            if i > 0 {
                self.hard_link_names += 1;
            }
            let _ = self.builder.add_mft(
                BuildEntry {
                    key,
                    parent: Some(entry_key(volume, n.parent.record, 0)),
                    name: n.name.as_name(),
                    kind,
                    meta: s.meta,
                    reconstructed: false,
                },
                mft(i > 0),
            );
        }
    }

    /// Builds the store and the record maps.
    pub fn finish(self) -> NtfsBuild {
        let (store, report, keys) = self.builder.build_with_keys();
        let orphans = report
            .orphans
            .iter()
            .copied()
            .filter(|k| !self.below_system.contains(k))
            .collect();
        NtfsBuild {
            maps: VolumeMap::from_keys(&keys, self.roots.len()),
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

/// A record number as the store keeps it. NTFS on Windows holds at most
/// 2^32 - 1 files; anything larger would be a damaged reference and is kept
/// as 0 (no record), which only means the entry is not found by number.
fn record_u32(record: u64) -> u32 {
    u32::try_from(record).unwrap_or(0)
}

/// Volume of an entry not under any of the given roots.
const NO_VOLUME: u8 = u8::MAX;
/// Not worked out yet.
const UNSET: u8 = u8::MAX - 1;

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

impl ApplyStats {
    /// True when the store changed.
    pub fn changed(&self) -> bool {
        self.inserted + self.renamed + self.moved + self.updated + self.deleted > 0
    }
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
    /// One map per volume (`volumes` of them) for a store whose entry `id`
    /// has key `keys[id]` (from [`StoreBuilder::build_with_keys`]).
    pub fn from_keys(keys: &[u64], volumes: usize) -> Vec<Self> {
        let mut maps = vec![Self::default(); volumes];
        let mut extra: Vec<(usize, u64, usize, u32)> = Vec::new();
        for (id, &k) in keys.iter().enumerate() {
            let (volume, record, link) = key_parts(k);
            let Some(map) = maps.get_mut(volume) else {
                continue;
            };
            if link == 0 {
                let r = record as usize;
                if r >= map.primary.len() {
                    map.primary.resize(r + 1, NONE);
                }
                map.primary[r] = id as u32;
            } else {
                extra.push((volume, record, link, id as u32));
            }
        }
        extra.sort_unstable();
        for (volume, record, _, id) in extra {
            maps[volume].links.entry(record).or_default().push(id);
        }
        maps
    }

    /// One map per root in `roots` (the volume roots, in volume order), from
    /// the store's MFT record column: each live entry below a root goes to
    /// that root's map under its record number, as primary entry unless it
    /// is flagged as a further hard-link name. `None` when the store has no
    /// record column (built by the crawler, or loaded from a snapshot written
    /// before M1.7) or more roots are given than a store key can tell apart.
    ///
    /// Further hard-link names come out in id order, which may differ from
    /// the order of the record's names; [`VolumeMap::apply`] then renames or
    /// moves them into place on the next change of that record.
    pub fn from_store(store: &Store, roots: &[EntryId]) -> Option<Vec<Self>> {
        let records = store.mft_record_column()?;
        if roots.len() > MAX_VOLUMES {
            return None;
        }
        let n = store.len();
        // The volume of every entry: its root's position in `roots`.
        let mut volume = vec![UNSET; n];
        for (v, root) in roots.iter().enumerate() {
            if let Some(slot) = volume.get_mut(root.index()) {
                *slot = v as u8;
            }
        }
        let mut path: Vec<usize> = Vec::new();
        for id in 0..n {
            if volume[id] != UNSET {
                continue;
            }
            // Walk up to an entry whose volume is known, then fill the path.
            let mut at = id;
            let found = loop {
                if volume[at] != UNSET {
                    break volume[at];
                }
                path.push(at);
                match store.parent(EntryId::new(at as u32)) {
                    Some(p) => at = p.index(),
                    None => break NO_VOLUME,
                }
            };
            for &e in &path {
                volume[e] = found;
            }
            path.clear();
        }
        let mut maps = vec![Self::default(); roots.len()];
        for id in store.iter() {
            let Some(map) = maps.get_mut(usize::from(volume[id.index()])) else {
                continue;
            };
            let record = records[id.index()];
            if record == 0 {
                continue;
            }
            if store.is_hard_link_secondary(id) {
                map.links
                    .entry(u64::from(record))
                    .or_default()
                    .push(id.as_u32());
            } else {
                let r = record as usize;
                if r >= map.primary.len() {
                    map.primary.resize(r + 1, NONE);
                }
                map.primary[r] = id.as_u32();
            }
        }
        Some(maps)
    }

    /// Record numbers with live entries in `store`, ascending (for tests
    /// and checks).
    pub fn records(&self, store: &Store) -> Vec<u64> {
        let live = |id: u32| id != NONE && store.is_live(EntryId::new(id));
        let mut out: Vec<u64> = self
            .primary
            .iter()
            .enumerate()
            .filter(|&(_, &id)| live(id))
            .map(|(r, _)| r as u64)
            .chain(
                self.links
                    .iter()
                    .filter(|(_, ids)| ids.iter().any(|&id| live(id)))
                    .map(|(&r, _)| r),
            )
            .collect();
        out.sort_unstable();
        out.dedup();
        out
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
            let _ = store.set_mft_record(id, record_u32(s.record));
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
