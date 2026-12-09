//! The columnar entry store (`docs/ARCHITECTURE.md`, section 3.2).
//!
//! Every file or folder is an entry with a dense [`EntryId`]. Its data lives in
//! plain vectors of fixed-width values, one per column (struct of arrays):
//!
//! | Column | Type | Present |
//! |---|---|---|
//! | name offset | `u32` | always; into the name pool |
//! | parent | `u32` | always; `u32::MAX` for volume roots |
//! | flags | `u16` | always; see [`flags`] |
//! | size | `u64` | default on; for folders the folder size |
//! | date modified | `u64` FILETIME | default on |
//! | date created, date accessed | `u64` FILETIME | optional |
//! | attributes | `u32` | optional |
//! | MFT sequence | `u16` | stores built from NTFS (`source::ntfs`) |
//!
//! The name pool is one contiguous byte buffer. Each name is a varint length
//! (1 byte under 128, else 2) followed by its WTF-8 bytes ([`Name`]).
//!
//! # Ids are not recycled
//!
//! Deleting an entry only sets its tombstone flag; every iterator skips
//! tombstones. Ids are reclaimed only by an explicit [`Store::compact`], which
//! returns an old-to-new [`IdMap`]. There is no free list, because a reused id
//! would break the orders that make scans fast: its new name would sit out of
//! pool order and its parent could have a larger id. It would also silently
//! change the meaning of ids held by result sets and rank columns, whereas a
//! compaction is one explicit event that those holders remap through the map.
//!
//! # Orders a scanner can rely on
//!
//! - **Name order.** After a bulk build or a compaction the names sit in the
//!   pool in id order, so a scanner can walk `name_pool()[..ordered_name_end()]`
//!   and map a hit back to its entry with a forward cursor over
//!   [`name_offsets`](Store::name_offsets). An insert appends its name at the
//!   end of the pool and keeps that order (its id is the largest). A rename
//!   appends the new name at the end and leaves the old bytes as dead space in
//!   place; the entry is then listed in [`Store::names_out_of_order`] and its
//!   offset points past `ordered_name_end()`, until the next compaction. Inserts made while that
//!   list is not empty are listed too. A scanner therefore walks the ordered
//!   region, rejects hits that are not inside the name the cursor points at
//!   (dead space belongs to no entry), skips listed and tombstoned entries in
//!   that walk, then checks the listed entries one by one.
//! - **Parent order.** After a bulk build or a compaction every parent id is
//!   smaller than its children's ids and siblings are adjacent. Inserts keep
//!   "parent id < child id". Only [`Store::move_entry`] can break it, when an
//!   entry moves under a folder with a larger id (for example, a folder moved
//!   into a newer folder). [`Store::parent_order_intact`] is an O(1) check.
//!   Sibling adjacency is not kept after inserts and moves.
//!
//! # Concurrency
//!
//! One writer, many readers (ARCHITECTURE 3.7): mutations take `&mut self`,
//! reads take `&self` and have no interior mutability, and the store is
//! `Send + Sync`.

mod builder;
mod changes;
mod columns;
mod name;
mod parts;

pub use builder::{BuildEntry, BuildReport, MftFields, StoreBuilder};
pub use changes::ChangeLog;
pub use columns::{ATTRIBUTE_DIRECTORY, ColumnConfig, Meta, UNKNOWN_ATTRIBUTES, UNKNOWN_U64};
pub use name::{MAX_NAME_BYTES, MAX_NAME_UNITS, Name, NameBuf, NameError};
pub(crate) use parts::StoreParts;

pub(crate) use columns::MetaColumns;
use columns::{opt_vec_bytes, vec_bytes};

use crate::index::tree::ChildIndex;
use std::fmt;

/// Bits of the flags column.
///
/// Bits 0 to 4 are used. Bits 5 to 7 and 12 to 15 are reserved: offline
/// entries and the volume index (16 volumes per store; more use a second
/// store), which arrive with the service (M1.6).
pub mod flags {
    /// The entry is a folder.
    pub const FOLDER: u16 = 0x0001;
    /// The entry is a volume root (`C:`); it has no parent.
    pub const ROOT: u16 = 0x0002;
    /// The entry was deleted; its id stays allocated until a compaction.
    pub const TOMBSTONE: u16 = 0x0004;
    /// The folder was created only because a file list named something below
    /// it (Everything's "reconstructed folder").
    pub const RECONSTRUCTED: u16 = 0x0008;
    /// A further hard-link name of a file (NTFS: one MFT record with several
    /// names). The entry is a full entry with its own name and parent; the
    /// flag only says that the same file is also listed under another name,
    /// the entry without the flag.
    pub const HARD_LINK_SECONDARY: u16 = 0x0010;
    /// Reserved (M1.6): the entry's volume is offline.
    pub const OFFLINE: u16 = 0x0020;
    /// Reserved (M1.6): volume index, bits 12 to 15.
    pub const VOLUME_MASK: u16 = 0xF000;
    /// Shift of the volume index.
    pub const VOLUME_SHIFT: u32 = 12;
}

/// Dense id of an entry: its row in every column.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct EntryId(u32);

impl EntryId {
    /// Wraps a raw id.
    pub const fn new(raw: u32) -> Self {
        Self(raw)
    }

    /// The raw id.
    pub const fn as_u32(self) -> u32 {
        self.0
    }

    /// The id as a column index.
    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

impl fmt::Debug for EntryId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{}", self.0)
    }
}

/// Raw parent value of a volume root.
pub const NO_PARENT: u32 = u32::MAX;

/// Most entries a store can hold (ids `0..u32::MAX`; `u32::MAX` means "none").
pub const MAX_ENTRIES: usize = u32::MAX as usize;

/// File or folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// A file.
    File,
    /// A folder.
    Folder,
}

/// Why a mutation was refused. A refused mutation changes nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StoreError {
    /// The id is outside the store.
    NoSuchEntry(EntryId),
    /// The entry is tombstoned.
    Deleted(EntryId),
    /// The operation needs a folder (a parent, a move target).
    NotAFolder(EntryId),
    /// The operation needs a file (folder sizes are computed, not set).
    IsAFolder(EntryId),
    /// Volume roots cannot be moved.
    IsARoot(EntryId),
    /// The move target is the entry itself or one of its descendants.
    WouldCreateCycle {
        /// The entry being moved.
        entry: EntryId,
        /// The requested new parent.
        new_parent: EntryId,
    },
    /// `delete` of a folder that still has live children; use `delete_subtree`.
    HasLiveChildren(EntryId),
    /// The store already holds [`MAX_ENTRIES`] entries.
    TooManyEntries,
    /// The name pool would pass 4 GiB (offsets are `u32`); compact first.
    NamePoolFull,
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoSuchEntry(id) => write!(f, "no entry {id:?}"),
            Self::Deleted(id) => write!(f, "entry {id:?} is deleted"),
            Self::NotAFolder(id) => write!(f, "entry {id:?} is not a folder"),
            Self::IsAFolder(id) => write!(f, "entry {id:?} is a folder"),
            Self::IsARoot(id) => write!(f, "entry {id:?} is a volume root"),
            Self::WouldCreateCycle { entry, new_parent } => write!(
                f,
                "moving {entry:?} under {new_parent:?} would put it inside itself"
            ),
            Self::HasLiveChildren(id) => write!(f, "folder {id:?} still has children"),
            Self::TooManyEntries => write!(f, "the store is full"),
            Self::NamePoolFull => write!(f, "the name pool is full"),
        }
    }
}

impl std::error::Error for StoreError {}

/// Old-to-new id map returned by [`Store::compact`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IdMap {
    old_to_new: Vec<u32>,
}

impl IdMap {
    /// The new id of an old one, or `None` if it was a tombstone.
    pub fn get(&self, old: EntryId) -> Option<EntryId> {
        match self.old_to_new.get(old.index()) {
            Some(&new) if new != NO_PARENT => Some(EntryId(new)),
            _ => None,
        }
    }

    /// The raw map: `old_to_new()[old] == u32::MAX` for removed entries.
    pub fn old_to_new(&self) -> &[u32] {
        &self.old_to_new
    }
}

/// Heap bytes per column, from [`Store::heap_bytes`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StoreMemory {
    /// Name offset column.
    pub name_offsets: usize,
    /// Name pool.
    pub name_pool: usize,
    /// Parent column.
    pub parents: usize,
    /// Flags column.
    pub flags: usize,
    /// Size column.
    pub size: usize,
    /// Date modified column.
    pub date_modified: usize,
    /// Date created column.
    pub date_created: usize,
    /// Date accessed column.
    pub date_accessed: usize,
    /// Attributes column.
    pub attributes: usize,
    /// MFT sequence column (stores built from NTFS only).
    pub mft_sequence: usize,
    /// MFT record number column (stores built from NTFS only).
    pub mft_record: usize,
    /// Root list and out-of-order name list.
    pub bookkeeping: usize,
    /// Lazy children index (CSR), when built.
    pub children_index: usize,
}

impl StoreMemory {
    /// Every column except the lazy children index.
    pub fn columns_total(&self) -> usize {
        self.name_offsets
            + self.name_pool
            + self.parents
            + self.flags
            + self.size
            + self.date_modified
            + self.date_created
            + self.date_accessed
            + self.attributes
            + self.mft_sequence
            + self.mft_record
            + self.bookkeeping
    }

    /// Everything, the children index included.
    pub fn total(&self) -> usize {
        self.columns_total() + self.children_index
    }
}

/// The entry store. See the module documentation.
#[derive(Clone)]
pub struct Store {
    pub(crate) config: ColumnConfig,
    pub(crate) name_offsets: Vec<u32>,
    pub(crate) name_pool: Vec<u8>,
    pub(crate) parents: Vec<u32>,
    pub(crate) flags: Vec<u16>,
    pub(crate) meta: MetaColumns,
    /// MFT sequence number per entry, in stores built from NTFS; 0 for
    /// entries inserted later without one.
    pub(crate) mft_sequence: Option<Vec<u16>>,
    /// MFT record number per entry, in stores built from NTFS (M1.7: the
    /// record-to-entry maps are rebuilt from it after a snapshot load); 0 for
    /// entries without one (record 0 is `$MFT`, never an entry).
    pub(crate) mft_record: Option<Vec<u32>>,
    /// Live volume roots, ascending.
    pub(crate) roots: Vec<u32>,
    pub(crate) live: usize,
    /// Names of ids not listed in `names_out_of_order` sit below this offset, in
    /// id order.
    pub(crate) ordered_name_end: usize,
    /// Ids whose current name was appended out of id order, ascending.
    pub(crate) names_out_of_order: Vec<u32>,
    /// Pool bytes no entry refers to any more (old names of renamed entries).
    pub(crate) dead_name_bytes: usize,
    /// Live entries whose parent id is larger than their own id.
    pub(crate) parent_order_breaks: usize,
    pub(crate) children: Option<ChildIndex>,
    /// Content version, unique in the process (see [`Store::generation`]).
    pub(crate) generation: u64,
    /// Entries changed since a baseline, while tracking is on
    /// ([`Store::track_changes`]).
    pub(crate) changes: Option<Box<ChangeLog>>,
}

impl Default for Store {
    fn default() -> Self {
        Self::new(ColumnConfig::DEFAULT)
    }
}

impl Store {
    /// An empty store with the given optional columns.
    pub fn new(config: ColumnConfig) -> Self {
        Self {
            config,
            name_offsets: Vec::new(),
            name_pool: Vec::new(),
            parents: Vec::new(),
            flags: Vec::new(),
            meta: MetaColumns::new(config, 0),
            mft_sequence: None,
            mft_record: None,
            roots: Vec::new(),
            live: 0,
            ordered_name_end: 0,
            names_out_of_order: Vec::new(),
            dead_name_bytes: 0,
            parent_order_breaks: 0,
            children: Some(ChildIndex::empty()),
            generation: next_generation(),
            changes: None,
        }
    }

    // ----- shape -------------------------------------------------------------

    /// The optional columns this store keeps.
    pub fn config(&self) -> ColumnConfig {
        self.config
    }

    /// Number of ids, tombstones included. Valid ids are `0..len()`.
    pub fn len(&self) -> usize {
        self.flags.len()
    }

    /// True when the store has no ids at all.
    pub fn is_empty(&self) -> bool {
        self.flags.is_empty()
    }

    /// Number of live (not tombstoned) entries.
    pub fn live_count(&self) -> usize {
        self.live
    }

    /// Number of tombstoned ids waiting for a compaction.
    pub fn tombstone_count(&self) -> usize {
        self.len() - self.live
    }

    /// Live entries in id order.
    pub fn iter(&self) -> impl Iterator<Item = EntryId> + '_ {
        self.flags
            .iter()
            .enumerate()
            .filter(|(_, f)| **f & flags::TOMBSTONE == 0)
            .map(|(i, _)| EntryId(i as u32))
    }

    /// Live volume roots in id order.
    pub fn roots(&self) -> impl Iterator<Item = EntryId> + '_ {
        self.roots.iter().map(|&r| EntryId(r))
    }

    // ----- per-entry reads ---------------------------------------------------
    // These panic on an id outside `0..len()`, like slice indexing. They also
    // answer for tombstoned ids (their last values); use `is_live` to tell.

    /// True if `id` is inside the store and not tombstoned.
    pub fn is_live(&self, id: EntryId) -> bool {
        self.flags
            .get(id.index())
            .is_some_and(|f| f & flags::TOMBSTONE == 0)
    }

    /// The flags of an entry.
    pub fn flags(&self, id: EntryId) -> u16 {
        self.flags[id.index()]
    }

    /// True for folders (roots included).
    pub fn is_folder(&self, id: EntryId) -> bool {
        self.flags(id) & flags::FOLDER != 0
    }

    /// True for volume roots.
    pub fn is_root(&self, id: EntryId) -> bool {
        self.flags(id) & flags::ROOT != 0
    }

    /// True for folders reconstructed from file-list paths.
    pub fn is_reconstructed(&self, id: EntryId) -> bool {
        self.flags(id) & flags::RECONSTRUCTED != 0
    }

    /// The parent folder, `None` for volume roots.
    pub fn parent(&self, id: EntryId) -> Option<EntryId> {
        let p = self.parents[id.index()];
        (p != NO_PARENT).then_some(EntryId(p))
    }

    /// The entry's name.
    pub fn name(&self, id: EntryId) -> Name<'_> {
        Name::from_trusted(read_pool_name(
            &self.name_pool,
            self.name_offsets[id.index()] as usize,
        ))
    }

    /// All metadata. Disabled columns read as unknown. For a folder, `size` is
    /// the folder size.
    pub fn meta(&self, id: EntryId) -> Meta {
        self.meta.get(id.index())
    }

    /// Size in bytes (folder size for folders); `None` when unknown or not indexed.
    pub fn size(&self, id: EntryId) -> Option<u64> {
        known(self.meta(id).size)
    }

    /// Date modified; `None` when unknown or not indexed.
    pub fn date_modified(&self, id: EntryId) -> Option<u64> {
        known(self.meta(id).date_modified)
    }

    /// Date created; `None` when unknown or not indexed.
    pub fn date_created(&self, id: EntryId) -> Option<u64> {
        known(self.meta(id).date_created)
    }

    /// Date accessed; `None` when unknown or not indexed.
    pub fn date_accessed(&self, id: EntryId) -> Option<u64> {
        known(self.meta(id).date_accessed)
    }

    /// Attributes; `None` when unknown or not indexed.
    pub fn attributes(&self, id: EntryId) -> Option<u32> {
        let a = self.meta(id).attributes;
        (a != UNKNOWN_ATTRIBUTES).then_some(a)
    }

    /// True for a further hard-link name of a file ([`flags::HARD_LINK_SECONDARY`]).
    pub fn is_hard_link_secondary(&self, id: EntryId) -> bool {
        self.flags(id) & flags::HARD_LINK_SECONDARY != 0
    }

    /// The MFT record's sequence number, in stores built from NTFS; `None`
    /// for other stores. It tells a USN file reference to a reused record
    /// apart from the entry (M1.6). 0 for entries inserted without one.
    pub fn mft_sequence(&self, id: EntryId) -> Option<u16> {
        self.mft_sequence.as_ref().map(|col| col[id.index()])
    }

    /// The MFT record number, in stores built from NTFS; `None` for other
    /// stores. 0 for entries added without one. NTFS on Windows holds at
    /// most 2^32 - 1 files, so a record number fits in 32 bits.
    pub fn mft_record(&self, id: EntryId) -> Option<u32> {
        self.mft_record.as_ref().map(|col| col[id.index()])
    }

    // ----- raw columns for scanners, rank builders and snapshots ------------

    /// The name offset column (`name_offsets()[id]` is the start of the varint).
    pub fn name_offsets(&self) -> &[u32] {
        &self.name_offsets
    }

    /// The whole name pool.
    pub fn name_pool(&self) -> &[u8] {
        &self.name_pool
    }

    /// End of the region whose names sit in id order (see the module docs).
    pub fn ordered_name_end(&self) -> usize {
        self.ordered_name_end
    }

    /// Ids, ascending, whose name lies after [`Store::ordered_name_end`].
    /// Tombstoned ids may be listed; skip them.
    pub fn names_out_of_order(&self) -> &[u32] {
        &self.names_out_of_order
    }

    /// True when every name sits in the pool in id order with no dead space.
    pub fn name_order_intact(&self) -> bool {
        self.names_out_of_order.is_empty() && self.dead_name_bytes == 0
    }

    /// Pool bytes held by old names of renamed entries.
    pub fn dead_name_bytes(&self) -> usize {
        self.dead_name_bytes
    }

    /// The parent column (`u32::MAX` for roots).
    pub fn parents(&self) -> &[u32] {
        &self.parents
    }

    /// True when every live entry's parent id is smaller than its own id, so
    /// one pass in id order visits parents before children.
    pub fn parent_order_intact(&self) -> bool {
        self.parent_order_breaks == 0
    }

    /// The flags column.
    pub fn flags_column(&self) -> &[u16] {
        &self.flags
    }

    /// The size column, if indexed (folder slots hold folder sizes).
    pub fn size_column(&self) -> Option<&[u64]> {
        self.meta.size.as_deref()
    }

    /// The date modified column, if indexed.
    pub fn date_modified_column(&self) -> Option<&[u64]> {
        self.meta.date_modified.as_deref()
    }

    /// The date created column, if indexed.
    pub fn date_created_column(&self) -> Option<&[u64]> {
        self.meta.date_created.as_deref()
    }

    /// The date accessed column, if indexed.
    pub fn date_accessed_column(&self) -> Option<&[u64]> {
        self.meta.date_accessed.as_deref()
    }

    /// The attributes column, if indexed.
    pub fn attributes_column(&self) -> Option<&[u32]> {
        self.meta.attributes.as_deref()
    }

    /// The MFT sequence column, in stores built from NTFS.
    pub fn mft_sequence_column(&self) -> Option<&[u16]> {
        self.mft_sequence.as_deref()
    }

    /// The MFT record number column, in stores built from NTFS.
    pub fn mft_record_column(&self) -> Option<&[u32]> {
        self.mft_record.as_deref()
    }

    /// Heap bytes per column (capacities, so this is what the process holds).
    pub fn heap_bytes(&self) -> StoreMemory {
        StoreMemory {
            name_offsets: vec_bytes(&self.name_offsets),
            name_pool: vec_bytes(&self.name_pool),
            parents: vec_bytes(&self.parents),
            flags: vec_bytes(&self.flags),
            size: opt_vec_bytes(&self.meta.size),
            date_modified: opt_vec_bytes(&self.meta.date_modified),
            date_created: opt_vec_bytes(&self.meta.date_created),
            date_accessed: opt_vec_bytes(&self.meta.date_accessed),
            attributes: opt_vec_bytes(&self.meta.attributes),
            mft_sequence: opt_vec_bytes(&self.mft_sequence),
            mft_record: opt_vec_bytes(&self.mft_record),
            bookkeeping: vec_bytes(&self.roots)
                + vec_bytes(&self.names_out_of_order)
                + self.changes.as_ref().map_or(0, |c| c.heap_bytes()),
            children_index: self.children.as_ref().map_or(0, ChildIndex::heap_bytes),
        }
    }

    /// Releases spare vector capacity.
    /// A number that changes whenever the store's content changes. Each
    /// mutation takes a fresh value from a process-wide counter, so two stores
    /// share a generation only if one is an unchanged clone of the other. A
    /// search uses it to tell whether an earlier result set still describes
    /// this store (refinement, `query::Searcher`).
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Marks the content as changed (see [`Store::generation`]).
    pub(crate) fn touch(&mut self) {
        self.generation = next_generation();
    }

    /// Starts tracking changes from the current content (the baseline), or
    /// starts again from it: the change log is cleared. See [`ChangeLog`].
    pub fn track_changes(&mut self) {
        self.changes = Some(Box::new(ChangeLog::new(self.len(), self.generation)));
    }

    /// Stops tracking changes.
    pub fn stop_tracking_changes(&mut self) {
        self.changes = None;
    }

    /// The changes since the baseline, while tracking is on.
    pub fn changes(&self) -> Option<&ChangeLog> {
        self.changes.as_deref()
    }

    /// Marks an entry whose place in the name and path orders may have
    /// changed (inserted, deleted, renamed, moved).
    fn mark_placed(&mut self, id: u32) {
        if let Some(c) = &mut self.changes {
            c.mark_placed(id);
        }
    }

    /// Marks an entry whose size or date modified changed.
    fn mark_value(&mut self, id: u32) {
        if let Some(c) = &mut self.changes {
            c.mark_value(id);
        }
    }

    pub fn shrink_to_fit(&mut self) {
        self.name_offsets.shrink_to_fit();
        self.name_pool.shrink_to_fit();
        self.parents.shrink_to_fit();
        self.flags.shrink_to_fit();
        self.meta.shrink_to_fit();
        if let Some(col) = &mut self.mft_sequence {
            col.shrink_to_fit();
        }
        if let Some(col) = &mut self.mft_record {
            col.shrink_to_fit();
        }
        self.roots.shrink_to_fit();
        self.names_out_of_order.shrink_to_fit();
    }

    // ----- mutations ---------------------------------------------------------

    /// Adds a volume root (a folder with no parent), for example `C:`.
    pub fn insert_root(&mut self, name: Name<'_>, meta: &Meta) -> Result<EntryId, StoreError> {
        self.touch();
        let id = self.push_entry(NO_PARENT, name, flags::FOLDER | flags::ROOT, meta)?;
        self.roots.push(id.0);
        self.mark_placed(id.0);
        Ok(id)
    }

    /// Adds a file or folder under a live folder. The new id is the largest,
    /// so the name order and the parent order both still hold.
    pub fn insert(
        &mut self,
        parent: EntryId,
        name: Name<'_>,
        kind: Kind,
        meta: &Meta,
    ) -> Result<EntryId, StoreError> {
        self.touch();
        self.check_live(parent)?;
        if !self.is_folder(parent) {
            return Err(StoreError::NotAFolder(parent));
        }
        let f = match kind {
            Kind::File => 0,
            Kind::Folder => flags::FOLDER,
        };
        let id = self.push_entry(parent.0, name, f, meta)?;
        self.mark_placed(id.0);
        if kind == Kind::File {
            let size = self.file_size_contribution(id);
            self.add_to_ancestors(parent.0, size);
        }
        if let Some(ci) = &mut self.children {
            ci.note_child(parent.0, id.0);
        }
        self.check_children_patch();
        Ok(id)
    }

    fn push_entry(
        &mut self,
        parent: u32,
        name: Name<'_>,
        entry_flags: u16,
        meta: &Meta,
    ) -> Result<EntryId, StoreError> {
        if self.len() >= MAX_ENTRIES {
            return Err(StoreError::TooManyEntries);
        }
        let offset = self.append_name(name)?;
        let id = self.len() as u32;
        self.name_offsets.push(offset);
        if self.names_out_of_order.is_empty() {
            self.ordered_name_end = self.name_pool.len();
        } else {
            self.names_out_of_order.push(id);
        }
        self.parents.push(parent);
        self.flags.push(entry_flags);
        let mut m = meta.masked(self.config);
        if entry_flags & flags::FOLDER != 0 && self.config.size {
            // Folder sizes are computed from the files below, never given.
            m.size = 0;
        }
        self.meta.push(&m);
        if let Some(col) = &mut self.mft_sequence {
            col.push(0);
        }
        if let Some(col) = &mut self.mft_record {
            col.push(0);
        }
        self.live += 1;
        Ok(EntryId(id))
    }

    fn append_name(&mut self, name: Name<'_>) -> Result<u32, StoreError> {
        let offset = self.name_pool.len();
        let needed = offset + 2 + name.len();
        if needed > u32::MAX as usize {
            return Err(StoreError::NamePoolFull);
        }
        push_pool_name(&mut self.name_pool, name.as_bytes());
        Ok(offset as u32)
    }

    /// Renames an entry. The new name goes to the end of the pool (see the
    /// module docs on name order).
    pub fn rename(&mut self, id: EntryId, name: Name<'_>) -> Result<(), StoreError> {
        self.touch();
        self.check_live(id)?;
        let old_offset = self.name_offsets[id.index()] as usize;
        let old_len = pool_slot_len(&self.name_pool, old_offset);
        let new_offset = self.append_name(name)?;
        self.name_offsets[id.index()] = new_offset;
        self.mark_placed(id.0);
        if self.is_folder(id)
            && let Some(c) = &mut self.changes
        {
            c.folder_restructured(id.0);
        }
        self.dead_name_bytes += old_len;
        let is_last = id.index() + 1 == self.len();
        if self.names_out_of_order.is_empty() && is_last {
            // The last id's name may move to the end and stay in id order.
            self.ordered_name_end = self.name_pool.len();
        } else if let Err(pos) = self.names_out_of_order.binary_search(&id.0) {
            self.names_out_of_order.insert(pos, id.0);
        }
        Ok(())
    }

    /// Moves an entry (and its subtree) under another live folder. Breaks the
    /// parent order when the new parent's id is larger than the entry's.
    pub fn move_entry(&mut self, id: EntryId, new_parent: EntryId) -> Result<(), StoreError> {
        self.touch();
        self.check_live(id)?;
        self.check_live(new_parent)?;
        if self.is_root(id) {
            return Err(StoreError::IsARoot(id));
        }
        if !self.is_folder(new_parent) {
            return Err(StoreError::NotAFolder(new_parent));
        }
        // The new parent must not be the entry or below it.
        let mut p = new_parent.0;
        while p != NO_PARENT {
            if p == id.0 {
                return Err(StoreError::WouldCreateCycle {
                    entry: id,
                    new_parent,
                });
            }
            p = self.parents[p as usize];
        }
        let old_parent = self.parents[id.index()];
        if old_parent == new_parent.0 {
            return Ok(());
        }
        self.mark_placed(id.0);
        if self.is_folder(id)
            && let Some(c) = &mut self.changes
        {
            c.folder_restructured(id.0);
        }
        let contribution = self.size_contribution(id);
        self.add_to_ancestors(old_parent, contribution.wrapping_neg());
        self.add_to_ancestors(new_parent.0, contribution);
        if old_parent > id.0 {
            self.parent_order_breaks -= 1;
        }
        if new_parent.0 > id.0 {
            self.parent_order_breaks += 1;
        }
        self.parents[id.index()] = new_parent.0;
        if let Some(ci) = &mut self.children {
            ci.note_child(new_parent.0, id.0);
        }
        self.check_children_patch();
        Ok(())
    }

    /// Sets a file's size and updates the folder sizes above it.
    pub fn set_size(&mut self, id: EntryId, size: u64) -> Result<(), StoreError> {
        self.touch();
        self.check_live(id)?;
        if self.is_folder(id) {
            return Err(StoreError::IsAFolder(id));
        }
        let Some(col) = &mut self.meta.size else {
            return Ok(());
        };
        let old = std::mem::replace(&mut col[id.index()], size);
        let delta = known_or_zero(size).wrapping_sub(known_or_zero(old));
        if old != size {
            self.mark_value(id.0);
        }
        self.add_to_ancestors(self.parents[id.index()], delta);
        Ok(())
    }

    /// Sets the date modified (dropped if the column is not indexed).
    pub fn set_date_modified(&mut self, id: EntryId, value: u64) -> Result<(), StoreError> {
        self.touch();
        self.check_live(id)?;
        if let Some(c) = &mut self.meta.date_modified
            && std::mem::replace(&mut c[id.index()], value) != value
        {
            self.mark_value(id.0);
        }
        Ok(())
    }

    /// Sets the date created (dropped if the column is not indexed).
    pub fn set_date_created(&mut self, id: EntryId, value: u64) -> Result<(), StoreError> {
        self.touch();
        self.check_live(id)?;
        if let Some(c) = &mut self.meta.date_created {
            c[id.index()] = value;
        }
        Ok(())
    }

    /// Sets the date accessed (dropped if the column is not indexed).
    pub fn set_date_accessed(&mut self, id: EntryId, value: u64) -> Result<(), StoreError> {
        self.touch();
        self.check_live(id)?;
        if let Some(c) = &mut self.meta.date_accessed {
            c[id.index()] = value;
        }
        Ok(())
    }

    /// Sets the attributes (dropped if the column is not indexed).
    pub fn set_attributes(&mut self, id: EntryId, value: u32) -> Result<(), StoreError> {
        self.touch();
        self.check_live(id)?;
        if let Some(c) = &mut self.meta.attributes {
            c[id.index()] = value;
        }
        Ok(())
    }

    /// Sets the MFT sequence number (dropped if the store has no such column,
    /// that is, was not built from NTFS).
    pub fn set_mft_sequence(&mut self, id: EntryId, value: u16) -> Result<(), StoreError> {
        self.touch();
        self.check_live(id)?;
        if let Some(c) = &mut self.mft_sequence {
            c[id.index()] = value;
        }
        Ok(())
    }

    /// Sets the MFT record number (dropped if the store has no such column,
    /// that is, was not built from NTFS).
    pub fn set_mft_record(&mut self, id: EntryId, record: u32) -> Result<(), StoreError> {
        self.touch();
        self.check_live(id)?;
        if let Some(c) = &mut self.mft_record {
            c[id.index()] = record;
        }
        Ok(())
    }

    /// Sets or clears [`flags::HARD_LINK_SECONDARY`] on a file.
    pub fn set_hard_link_secondary(&mut self, id: EntryId, on: bool) -> Result<(), StoreError> {
        self.touch();
        self.check_live(id)?;
        if self.is_folder(id) {
            return Err(StoreError::IsAFolder(id));
        }
        let f = &mut self.flags[id.index()];
        if on {
            *f |= flags::HARD_LINK_SECONDARY;
        } else {
            *f &= !flags::HARD_LINK_SECONDARY;
        }
        Ok(())
    }

    /// Clears the reconstructed flag (a file list now names the folder itself).
    pub fn clear_reconstructed(&mut self, id: EntryId) -> Result<(), StoreError> {
        self.touch();
        self.check_live(id)?;
        self.flags[id.index()] &= !flags::RECONSTRUCTED;
        Ok(())
    }

    /// Tombstones a file or an empty folder. A folder with live children is
    /// refused with [`StoreError::HasLiveChildren`]; use
    /// [`delete_subtree`](Store::delete_subtree). Builds the children index if
    /// it is not built.
    pub fn delete(&mut self, id: EntryId) -> Result<(), StoreError> {
        self.touch();
        self.check_live(id)?;
        if self.is_folder(id) {
            self.ensure_children();
            if self.children(id).is_some_and(|mut c| c.next().is_some()) {
                return Err(StoreError::HasLiveChildren(id));
            }
        }
        let contribution = self.size_contribution(id);
        self.add_to_ancestors(self.parents[id.index()], contribution.wrapping_neg());
        self.tombstone(id.0);
        self.mark_placed(id.0);
        Ok(())
    }

    /// Tombstones an entry and everything below it; returns how many entries
    /// were deleted. Builds the children index if it is not built.
    pub fn delete_subtree(&mut self, id: EntryId) -> Result<usize, StoreError> {
        self.touch();
        self.check_live(id)?;
        self.ensure_children();
        let contribution = self.size_contribution(id);
        self.add_to_ancestors(self.parents[id.index()], contribution.wrapping_neg());
        let mut stack = vec![id.0];
        let mut doomed = Vec::new();
        while let Some(e) = stack.pop() {
            doomed.push(e);
            if let Some(children) = self.children(EntryId(e)) {
                stack.extend(children.map(|c| c.0));
            }
        }
        for &e in &doomed {
            self.tombstone(e);
            self.mark_placed(e);
        }
        Ok(doomed.len())
    }

    fn tombstone(&mut self, id: u32) {
        let i = id as usize;
        self.flags[i] |= flags::TOMBSTONE;
        self.live -= 1;
        let p = self.parents[i];
        if p != NO_PARENT && p > id {
            self.parent_order_breaks -= 1;
        }
        if p == NO_PARENT
            && let Ok(pos) = self.roots.binary_search(&id)
        {
            self.roots.remove(pos);
        }
    }

    /// Drops tombstones and rewrites every column in parent-first breadth-first
    /// order (parents before children, siblings adjacent, names in id order
    /// with no dead space). Returns the old-to-new id map.
    pub fn compact(&mut self) -> IdMap {
        self.touch();
        if let Some(c) = &mut self.changes {
            c.set_restructured();
        }
        self.ensure_children();
        let order = crate::index::tree::bfs_order(&self.roots, |p, out| {
            if let Some(c) = self.children(EntryId(p)) {
                out.extend(c.map(|e| e.0));
            }
        });
        let mut old_to_new = vec![NO_PARENT; self.len()];
        for (new, &old) in order.iter().enumerate() {
            old_to_new[old as usize] = new as u32;
        }
        let mut pool = Vec::with_capacity(self.name_pool.len() - self.dead_name_bytes);
        let mut offsets = Vec::with_capacity(order.len());
        let mut parents = Vec::with_capacity(order.len());
        let mut new_flags = Vec::with_capacity(order.len());
        for &old in &order {
            let o = old as usize;
            offsets.push(pool.len() as u32);
            push_pool_name(
                &mut pool,
                read_pool_name(&self.name_pool, self.name_offsets[o] as usize),
            );
            let p = self.parents[o];
            parents.push(if p == NO_PARENT {
                NO_PARENT
            } else {
                old_to_new[p as usize]
            });
            new_flags.push(self.flags[o]);
        }
        self.meta = self.meta.permute(&order);
        if let Some(col) = &self.mft_sequence {
            self.mft_sequence = Some(order.iter().map(|&old| col[old as usize]).collect());
        }
        if let Some(col) = &self.mft_record {
            self.mft_record = Some(order.iter().map(|&old| col[old as usize]).collect());
        }
        self.ordered_name_end = pool.len();
        self.name_pool = pool;
        self.name_offsets = offsets;
        self.parents = parents;
        self.flags = new_flags;
        self.roots = self.roots.iter().map(|&r| old_to_new[r as usize]).collect();
        self.live = order.len();
        self.names_out_of_order.clear();
        self.dead_name_bytes = 0;
        self.parent_order_breaks = 0;
        self.children = None;
        IdMap { old_to_new }
    }

    // ----- helpers -----------------------------------------------------------

    pub(crate) fn check_live(&self, id: EntryId) -> Result<(), StoreError> {
        match self.flags.get(id.index()) {
            None => Err(StoreError::NoSuchEntry(id)),
            Some(f) if f & flags::TOMBSTONE != 0 => Err(StoreError::Deleted(id)),
            Some(_) => Ok(()),
        }
    }

    /// What an entry adds to the folder sizes above it.
    pub(crate) fn size_contribution(&self, id: EntryId) -> u64 {
        match &self.meta.size {
            None => 0,
            Some(col) => {
                let v = col[id.index()];
                if self.is_folder(id) {
                    v
                } else {
                    known_or_zero(v)
                }
            }
        }
    }

    fn file_size_contribution(&self, id: EntryId) -> u64 {
        self.meta
            .size
            .as_ref()
            .map_or(0, |col| known_or_zero(col[id.index()]))
    }

    /// Adds `delta` (two's complement for decreases) to the size of `start` and
    /// every folder above it.
    pub(crate) fn add_to_ancestors(&mut self, start: u32, delta: u64) {
        if delta == 0 {
            return;
        }
        let Some(col) = &mut self.meta.size else {
            return;
        };
        let mut p = start;
        while p != NO_PARENT {
            col[p as usize] = col[p as usize].wrapping_add(delta);
            if let Some(c) = &mut self.changes {
                c.mark_value(p);
            }
            p = self.parents[p as usize];
        }
    }
}

impl PartialEq for Store {
    /// Compares content: every column, the pool and the order bookkeeping. The
    /// lazy children index, the change log and spare capacity are not
    /// compared.
    fn eq(&self, other: &Self) -> bool {
        self.config == other.config
            && self.name_offsets == other.name_offsets
            && self.name_pool == other.name_pool
            && self.parents == other.parents
            && self.flags == other.flags
            && self.meta == other.meta
            && self.mft_sequence == other.mft_sequence
            && self.mft_record == other.mft_record
            && self.roots == other.roots
            && self.live == other.live
            && self.ordered_name_end == other.ordered_name_end
            && self.names_out_of_order == other.names_out_of_order
            && self.dead_name_bytes == other.dead_name_bytes
            && self.parent_order_breaks == other.parent_order_breaks
    }
}

impl Eq for Store {}

impl fmt::Debug for Store {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Store")
            .field("config", &self.config)
            .field("len", &self.len())
            .field("live", &self.live)
            .field("roots", &self.roots.len())
            .field("pool_bytes", &self.name_pool.len())
            .field("names_out_of_order", &self.names_out_of_order.len())
            .field("parent_order_intact", &self.parent_order_intact())
            .finish()
    }
}

/// Next value of the process-wide generation counter.
pub(crate) fn next_generation() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

fn known(v: u64) -> Option<u64> {
    (v != UNKNOWN_U64).then_some(v)
}

/// Unknown file sizes count as 0 in folder sizes (PARITY D-019).
pub(crate) fn known_or_zero(v: u64) -> u64 {
    if v == UNKNOWN_U64 { 0 } else { v }
}

/// Appends a name with its varint length.
pub(crate) fn push_pool_name(pool: &mut Vec<u8>, bytes: &[u8]) {
    let len = bytes.len();
    debug_assert!(len <= MAX_NAME_BYTES);
    if len < 0x80 {
        pool.push(len as u8);
    } else {
        pool.push(0x80 | (len & 0x7F) as u8);
        pool.push((len >> 7) as u8);
    }
    pool.extend_from_slice(bytes);
}

/// Reads the varint length at `offset`: `(header bytes, name length)`.
#[inline]
pub fn pool_name_header(pool: &[u8], offset: usize) -> (usize, usize) {
    let b0 = pool[offset];
    if b0 < 0x80 {
        (1, usize::from(b0))
    } else {
        (
            2,
            usize::from(b0 & 0x7F) | (usize::from(pool[offset + 1]) << 7),
        )
    }
}

/// The name bytes of the slot at `offset`.
#[inline]
pub(crate) fn read_pool_name(pool: &[u8], offset: usize) -> &[u8] {
    let (h, len) = pool_name_header(pool, offset);
    &pool[offset + h..offset + h + len]
}

fn pool_slot_len(pool: &[u8], offset: usize) -> usize {
    let (h, len) = pool_name_header(pool, offset);
    h + len
}

#[cfg(test)]
mod tests;
