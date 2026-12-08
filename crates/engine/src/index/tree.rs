//! The folder tree over the store's parent column: full paths, depth, children,
//! child counts and folder sizes.
//!
//! # Children index
//!
//! Children come from a CSR index (offsets plus one flat child list, in id
//! order per parent), built from the parent column on first use by
//! [`Store::ensure_children`]. Building needs `&mut Store`, so read paths stay
//! free of interior mutability; readers get `None` from [`Store::children`]
//! while the index is not built, and the writer calls `ensure_children` at the
//! end of a batch.
//!
//! Structural changes patch the index instead of discarding it at once: a
//! tombstone needs nothing (lookups skip tombstones), and an insert or a move
//! adds the child to a small per-parent overflow list (lookups also skip a
//! listed child whose parent changed since). When the overflow passes
//! `max(4096, len / 32)` children the index is dropped, and the next
//! `ensure_children` rebuilds it in one O(n) pass.
//!
//! # Folder sizes
//!
//! With the size column on, a folder's size slot holds the total size of the
//! live files below it. [`StoreBuilder`](super::store::StoreBuilder) computes
//! them in bulk; every mutation then keeps them exact by adding the change to
//! the ancestor chain (O(depth)). Unknown file sizes count as 0, so a folder
//! size is always known (PARITY D-019).

use super::store::{EntryId, NO_PARENT, Store, flags};
use std::collections::BTreeMap;

/// Children index: CSR built from the parent column, plus a patch list.
#[derive(Clone, Debug, Default)]
pub(crate) struct ChildIndex {
    /// Number of ids covered by the CSR part.
    built_len: usize,
    /// `start[p]..start[p + 1]` is the range of `list` holding `p`'s children.
    start: Vec<u32>,
    list: Vec<u32>,
    /// Children added by inserts and moves since the build.
    extra: BTreeMap<u32, Vec<u32>>,
    extra_len: usize,
}

impl ChildIndex {
    pub(crate) fn empty() -> Self {
        Self {
            start: vec![0],
            ..Self::default()
        }
    }

    fn build(store: &Store) -> Self {
        let n = store.len();
        let mut start = vec![0u32; n + 1];
        for (i, &p) in store.parents.iter().enumerate() {
            if p != NO_PARENT && store.flags[i] & flags::TOMBSTONE == 0 {
                start[p as usize + 1] += 1;
            }
        }
        for i in 0..n {
            start[i + 1] += start[i];
        }
        let mut fill = start.clone();
        let mut list = vec![0u32; start[n] as usize];
        for (i, &p) in store.parents.iter().enumerate() {
            if p != NO_PARENT && store.flags[i] & flags::TOMBSTONE == 0 {
                let slot = &mut fill[p as usize];
                list[*slot as usize] = i as u32;
                *slot += 1;
            }
        }
        Self {
            built_len: n,
            start,
            list,
            extra: BTreeMap::new(),
            extra_len: 0,
        }
    }

    fn csr(&self, parent: u32) -> &[u32] {
        let p = parent as usize;
        if p < self.built_len {
            &self.list[self.start[p] as usize..self.start[p + 1] as usize]
        } else {
            &[]
        }
    }

    /// Records that `child` now sits under `parent`.
    pub(crate) fn note_child(&mut self, parent: u32, child: u32) {
        if self.csr(parent).binary_search(&child).is_ok() {
            return;
        }
        let v = self.extra.entry(parent).or_default();
        if !v.contains(&child) {
            v.push(child);
            self.extra_len += 1;
        }
    }

    pub(crate) fn heap_bytes(&self) -> usize {
        self.start.capacity() * 4
            + self.list.capacity() * 4
            + self
                .extra
                .values()
                .map(|v| v.capacity() * 4 + 32)
                .sum::<usize>()
    }
}

/// Live children of one folder, from [`Store::children`].
pub struct Children<'a> {
    store: &'a Store,
    parent: u32,
    csr: std::slice::Iter<'a, u32>,
    extra: std::slice::Iter<'a, u32>,
}

impl Iterator for Children<'_> {
    type Item = EntryId;

    fn next(&mut self) -> Option<EntryId> {
        loop {
            let c = *self.csr.next().or_else(|| self.extra.next())?;
            let i = c as usize;
            if self.store.parents[i] == self.parent && self.store.flags[i] & flags::TOMBSTONE == 0 {
                return Some(EntryId::new(c));
            }
        }
    }
}

/// Direct children of a folder by kind.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChildCounts {
    /// Files directly inside the folder.
    pub files: u32,
    /// Folders directly inside the folder.
    pub folders: u32,
}

/// Parent-first breadth-first order from `roots`: every parent before its
/// children, and each parent's children adjacent, in the order `children`
/// appends them.
pub(crate) fn bfs_order(roots: &[u32], mut children: impl FnMut(u32, &mut Vec<u32>)) -> Vec<u32> {
    let mut out = roots.to_vec();
    let mut i = 0;
    while i < out.len() {
        let p = out[i];
        children(p, &mut out);
        i += 1;
    }
    out
}

impl Store {
    /// Builds the children index if it is not built.
    pub fn ensure_children(&mut self) {
        if self.children.is_none() {
            self.children = Some(ChildIndex::build(self));
        }
    }

    /// True when [`children`](Store::children) can answer.
    pub fn children_ready(&self) -> bool {
        self.children.is_some()
    }

    /// Drops the index once its patch list is too long; the next
    /// `ensure_children` rebuilds it.
    pub(crate) fn check_children_patch(&mut self) {
        if let Some(ci) = &self.children
            && ci.extra_len > 4096.max(self.len() / 32)
        {
            self.children = None;
        }
    }

    /// Live children of `id` (CSR part in id order, then later additions), or
    /// `None` when the index is not built.
    pub fn children(&self, id: EntryId) -> Option<Children<'_>> {
        let ci = self.children.as_ref()?;
        Some(Children {
            store: self,
            parent: id.as_u32(),
            csr: ci.csr(id.as_u32()).iter(),
            extra: ci
                .extra
                .get(&id.as_u32())
                .map_or(&[][..], Vec::as_slice)
                .iter(),
        })
    }

    /// Number of direct live children, files and folders separately, or `None`
    /// when the index is not built.
    pub fn child_counts(&self, id: EntryId) -> Option<ChildCounts> {
        let mut counts = ChildCounts::default();
        for c in self.children(id)? {
            if self.is_folder(c) {
                counts.folders += 1;
            } else {
                counts.files += 1;
            }
        }
        Some(counts)
    }

    /// Number of ancestors: 0 for a volume root, 1 for `C:\Users`.
    pub fn depth(&self, id: EntryId) -> u32 {
        let mut depth = 0;
        let mut p = self.parents[id.index()];
        while p != NO_PARENT {
            depth += 1;
            p = self.parents[p as usize];
        }
        depth
    }

    /// Appends the folder part of the path, Everything's "Path" column: empty
    /// for a root, `C:\Users` for `C:\Users\Desktop`. WTF-8 bytes.
    pub fn path_into(&self, id: EntryId, out: &mut Vec<u8>) {
        if let Some(p) = self.parent(id) {
            self.full_path_into(p, out);
        }
    }

    /// Appends the full path, `C:\Users\Desktop`; a root's full path is its
    /// name (`C:`). WTF-8 bytes.
    pub fn full_path_into(&self, id: EntryId, out: &mut Vec<u8>) {
        let mut chain = Vec::with_capacity(16);
        let mut e = id.as_u32();
        while e != NO_PARENT {
            chain.push(e);
            e = self.parents[e as usize];
        }
        for (k, &e) in chain.iter().rev().enumerate() {
            if k > 0 {
                out.push(b'\\');
            }
            out.extend_from_slice(self.name(EntryId::new(e)).as_bytes());
        }
    }

    /// The full path as a string (unpaired surrogates become U+FFFD).
    pub fn full_path(&self, id: EntryId) -> String {
        let mut buf = Vec::new();
        self.full_path_into(id, &mut buf);
        match String::from_utf8(buf) {
            Ok(s) => s,
            Err(e) => wtf8_lossy(e.as_bytes()),
        }
    }

    /// The folder size: total size of the live files below, unknown sizes
    /// counted as 0. `None` for files and when the size column is off.
    pub fn folder_size(&self, id: EntryId) -> Option<u64> {
        if !self.is_folder(id) {
            return None;
        }
        self.meta.size.as_ref().map(|c| c[id.index()])
    }

    /// Recomputes every folder size from the file sizes in one pass.
    pub fn recompute_folder_sizes(&mut self) {
        self.touch();
        if self.meta.size.is_none() {
            return;
        }
        let order: Vec<u32> = if self.parent_order_intact() {
            (0..self.len() as u32).collect()
        } else {
            self.ensure_children();
            bfs_order(&self.roots, |p, out| {
                if let Some(c) = self.children(EntryId::new(p)) {
                    out.extend(c.map(EntryId::as_u32));
                }
            })
        };
        let flags_col = &self.flags;
        let parents = &self.parents;
        let Some(sizes) = &mut self.meta.size else {
            return;
        };
        // Tombstoned slots keep their last value; nothing reads them.
        for (i, f) in flags_col.iter().enumerate() {
            if f & (flags::FOLDER | flags::TOMBSTONE) == flags::FOLDER {
                sizes[i] = 0;
            }
        }
        // Children before parents: reverse of a parent-first order.
        for &e in order.iter().rev() {
            let i = e as usize;
            let f = flags_col[i];
            if f & flags::TOMBSTONE != 0 {
                continue;
            }
            let p = parents[i];
            if p == NO_PARENT {
                continue;
            }
            let v = if f & flags::FOLDER != 0 {
                sizes[i]
            } else {
                super::store::known_or_zero(sizes[i])
            };
            sizes[p as usize] = sizes[p as usize].wrapping_add(v);
        }
    }
}

/// Lossy conversion of WTF-8: each unpaired surrogate becomes U+FFFD.
fn wtf8_lossy(bytes: &[u8]) -> String {
    bytes
        .split(|&b| b == b'\\')
        .map(|part| match super::store::Name::from_wtf8(part) {
            Ok(n) => n.to_string_lossy().into_owned(),
            Err(_) => String::from_utf8_lossy(part).into_owned(),
        })
        .collect::<Vec<_>>()
        .join("\\")
}
