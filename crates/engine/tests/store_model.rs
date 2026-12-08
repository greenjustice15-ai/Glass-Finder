//! Model test: random insert, rename, move, delete, update and compaction
//! sequences run against the store and against a plain tree model; after every
//! step names, parents, children, full paths, depths, child counts, folder sizes
//! and the order bookkeeping must agree.

use gf_engine::index::store::{
    ColumnConfig, EntryId, Kind, Meta, Name, Store, StoreError, UNKNOWN_U64,
};
use proptest::prelude::*;
use std::collections::BTreeMap;

#[derive(Clone, Debug)]
struct ModelEntry {
    parent: Option<usize>,
    name: String,
    folder: bool,
    /// Files only; `UNKNOWN_U64` when unknown.
    size: u64,
    live: bool,
}

#[derive(Clone, Debug, Default)]
struct Model {
    entries: Vec<ModelEntry>,
}

impl Model {
    fn live(&self) -> Vec<usize> {
        (0..self.entries.len())
            .filter(|&i| self.entries[i].live)
            .collect()
    }

    fn children(&self, p: usize) -> Vec<usize> {
        (0..self.entries.len())
            .filter(|&i| self.entries[i].live && self.entries[i].parent == Some(p))
            .collect()
    }

    fn path(&self, i: usize) -> String {
        match self.entries[i].parent {
            None => self.entries[i].name.clone(),
            Some(p) => format!("{}\\{}", self.path(p), self.entries[i].name),
        }
    }

    fn depth(&self, i: usize) -> u32 {
        self.entries[i].parent.map_or(0, |p| self.depth(p) + 1)
    }

    fn is_ancestor_or_self(&self, a: usize, mut b: usize) -> bool {
        loop {
            if a == b {
                return true;
            }
            match self.entries[b].parent {
                Some(p) => b = p,
                None => return false,
            }
        }
    }

    fn total(&self, i: usize) -> u64 {
        let e = &self.entries[i];
        if !e.folder {
            return if e.size == UNKNOWN_U64 { 0 } else { e.size };
        }
        self.children(i).iter().map(|&c| self.total(c)).sum()
    }

    fn subtree(&self, i: usize, out: &mut Vec<usize>) {
        out.push(i);
        for c in self.children(i) {
            self.subtree(c, out);
        }
    }
}

#[derive(Clone, Debug)]
enum Op {
    InsertRoot(String),
    Insert {
        parent: usize,
        name: String,
        folder: bool,
        size: u64,
    },
    Rename(usize, String),
    Move(usize, usize),
    Delete(usize),
    DeleteSubtree(usize),
    SetSize(usize, u64),
    Compact,
}

fn name_strategy() -> impl Strategy<Value = String> {
    prop_oneof![
        8 => "[a-cA-C]{1,3}",
        2 => "[é文ü]{1,2}[a-c]?",
        1 => Just("😀.txt".to_string()),
    ]
}

fn size_strategy() -> impl Strategy<Value = u64> {
    prop_oneof![4 => 0u64..1000, 1 => Just(UNKNOWN_U64)]
}

fn op_strategy() -> impl Strategy<Value = Op> {
    prop_oneof![
        1 => name_strategy().prop_map(Op::InsertRoot),
        12 => (any::<usize>(), name_strategy(), any::<bool>(), size_strategy()).prop_map(
            |(parent, name, folder, size)| Op::Insert { parent, name, folder, size }
        ),
        3 => (any::<usize>(), name_strategy()).prop_map(|(i, n)| Op::Rename(i, n)),
        4 => (any::<usize>(), any::<usize>()).prop_map(|(a, b)| Op::Move(a, b)),
        2 => any::<usize>().prop_map(Op::Delete),
        1 => any::<usize>().prop_map(Op::DeleteSubtree),
        3 => (any::<usize>(), size_strategy()).prop_map(|(i, s)| Op::SetSize(i, s)),
        1 => Just(Op::Compact),
    ]
}

fn meta(size: u64) -> Meta {
    Meta {
        size,
        ..Meta::UNKNOWN
    }
}

fn id(i: usize) -> EntryId {
    EntryId::new(i as u32)
}

/// Applies one operation to both; returns an error message on disagreement.
fn apply(store: &mut Store, model: &mut Model, op: &Op) -> Result<(), String> {
    let live = model.live();
    let pick = |k: usize| live.get(k % live.len().max(1)).copied();
    match op {
        Op::InsertRoot(name) => {
            let got = store.insert_root(Name::new(name).unwrap(), &Meta::UNKNOWN);
            if got != Ok(id(model.entries.len())) {
                return Err(format!("insert_root gave {got:?}"));
            }
            model.entries.push(ModelEntry {
                parent: None,
                name: name.clone(),
                folder: true,
                size: UNKNOWN_U64,
                live: true,
            });
        }
        Op::Insert {
            parent,
            name,
            folder,
            size,
        } => {
            let Some(p) = pick(*parent) else {
                return Ok(());
            };
            let kind = if *folder { Kind::Folder } else { Kind::File };
            let got = store.insert(id(p), Name::new(name).unwrap(), kind, &meta(*size));
            if !model.entries[p].folder {
                if got != Err(StoreError::NotAFolder(id(p))) {
                    return Err(format!("insert under a file gave {got:?}"));
                }
                return Ok(());
            }
            if got != Ok(id(model.entries.len())) {
                return Err(format!("insert gave {got:?}"));
            }
            model.entries.push(ModelEntry {
                parent: Some(p),
                name: name.clone(),
                folder: *folder,
                size: if *folder { UNKNOWN_U64 } else { *size },
                live: true,
            });
        }
        Op::Rename(i, name) => {
            let Some(e) = pick(*i) else { return Ok(()) };
            store
                .rename(id(e), Name::new(name).unwrap())
                .map_err(|err| format!("rename: {err}"))?;
            model.entries[e].name = name.clone();
        }
        Op::Move(a, b) => {
            let (Some(e), Some(t)) = (pick(*a), pick(*b)) else {
                return Ok(());
            };
            let got = store.move_entry(id(e), id(t));
            let expected = if model.entries[e].parent.is_none() {
                Err(StoreError::IsARoot(id(e)))
            } else if !model.entries[t].folder {
                Err(StoreError::NotAFolder(id(t)))
            } else if model.is_ancestor_or_self(e, t) {
                Err(StoreError::WouldCreateCycle {
                    entry: id(e),
                    new_parent: id(t),
                })
            } else {
                Ok(())
            };
            if got != expected {
                return Err(format!("move gave {got:?}, expected {expected:?}"));
            }
            if got.is_ok() {
                model.entries[e].parent = Some(t);
            }
        }
        Op::Delete(i) => {
            let Some(e) = pick(*i) else { return Ok(()) };
            let got = store.delete(id(e));
            if model.entries[e].folder && !model.children(e).is_empty() {
                if got != Err(StoreError::HasLiveChildren(id(e))) {
                    return Err(format!("delete of a full folder gave {got:?}"));
                }
            } else {
                got.map_err(|err| format!("delete: {err}"))?;
                model.entries[e].live = false;
            }
        }
        Op::DeleteSubtree(i) => {
            let Some(e) = pick(*i) else { return Ok(()) };
            let mut doomed = Vec::new();
            model.subtree(e, &mut doomed);
            let got = store.delete_subtree(id(e));
            if got != Ok(doomed.len()) {
                return Err(format!(
                    "delete_subtree gave {got:?}, expected {}",
                    doomed.len()
                ));
            }
            for d in doomed {
                model.entries[d].live = false;
            }
        }
        Op::SetSize(i, size) => {
            let Some(e) = pick(*i) else { return Ok(()) };
            let got = store.set_size(id(e), *size);
            if model.entries[e].folder {
                if got != Err(StoreError::IsAFolder(id(e))) {
                    return Err(format!("set_size on a folder gave {got:?}"));
                }
            } else {
                got.map_err(|err| format!("set_size: {err}"))?;
                model.entries[e].size = *size;
            }
        }
        Op::Compact => {
            let map = store.compact();
            let mut next: BTreeMap<u32, ModelEntry> = BTreeMap::new();
            for (old, entry) in model.entries.iter().enumerate() {
                match map.get(id(old)) {
                    Some(new) if entry.live => {
                        let mut entry = entry.clone();
                        entry.parent = entry
                            .parent
                            .map(|p| map.get(id(p)).expect("live parent").index());
                        next.insert(new.as_u32(), entry);
                    }
                    None if !entry.live => {}
                    other => return Err(format!("compact mapped #{old} to {other:?}")),
                }
            }
            model.entries = next.into_values().collect();
        }
    }
    Ok(())
}

/// Compares every observable property.
fn check(store: &mut Store, model: &Model) -> Result<(), String> {
    store.ensure_children();
    if store.len() != model.entries.len() {
        return Err(format!("len {} vs {}", store.len(), model.entries.len()));
    }
    let live = model.live();
    if store.live_count() != live.len() {
        return Err("live count".into());
    }
    let iter: Vec<usize> = store.iter().map(EntryId::index).collect();
    if iter != live {
        return Err(format!("iter {iter:?} vs {live:?}"));
    }
    let roots: Vec<usize> = store.roots().map(EntryId::index).collect();
    let model_roots: Vec<usize> = live
        .iter()
        .copied()
        .filter(|&i| model.entries[i].parent.is_none())
        .collect();
    if roots != model_roots {
        return Err(format!("roots {roots:?} vs {model_roots:?}"));
    }
    for &i in &live {
        let e = &model.entries[i];
        let s = id(i);
        if store.name(s).as_str() != Some(e.name.as_str()) {
            return Err(format!("name of #{i}"));
        }
        if store.parent(s).map(EntryId::index) != e.parent {
            return Err(format!("parent of #{i}"));
        }
        if store.is_folder(s) != e.folder || store.is_root(s) != e.parent.is_none() {
            return Err(format!("kind of #{i}"));
        }
        if store.full_path(s) != model.path(i) {
            return Err(format!(
                "path of #{i}: {} vs {}",
                store.full_path(s),
                model.path(i)
            ));
        }
        if store.depth(s) != model.depth(i) {
            return Err(format!("depth of #{i}"));
        }
        let mut kids: Vec<usize> = store.children(s).unwrap().map(EntryId::index).collect();
        kids.sort_unstable();
        let model_kids = model.children(i);
        if kids != model_kids {
            return Err(format!("children of #{i}: {kids:?} vs {model_kids:?}"));
        }
        let counts = store.child_counts(s).unwrap();
        let folders = model_kids
            .iter()
            .filter(|&&c| model.entries[c].folder)
            .count();
        if (counts.folders as usize, counts.files as usize) != (folders, model_kids.len() - folders)
        {
            return Err(format!("child counts of #{i}"));
        }
        if e.folder {
            if store.folder_size(s) != Some(model.total(i)) {
                return Err(format!(
                    "folder size of #{i}: {:?} vs {}",
                    store.folder_size(s),
                    model.total(i)
                ));
            }
        } else if store.meta(s).size != e.size {
            return Err(format!("size of #{i}"));
        }
    }
    // Parent order flag.
    let intact = live
        .iter()
        .all(|&i| model.entries[i].parent.is_none_or(|p| p < i));
    if store.parent_order_intact() != intact {
        return Err(format!(
            "parent_order_intact {} vs {intact}",
            store.parent_order_intact()
        ));
    }
    // Name order bookkeeping.
    let ooo = store.names_out_of_order();
    if !ooo.windows(2).all(|w| w[0] < w[1]) {
        return Err("names_out_of_order not ascending".into());
    }
    let offsets = store.name_offsets();
    let mut last = None;
    for (i, &off) in offsets.iter().enumerate() {
        let off = off as usize;
        if ooo.binary_search(&(i as u32)).is_ok() {
            if off < store.ordered_name_end() {
                return Err(format!(
                    "#{i} listed out of order but inside the ordered region"
                ));
            }
        } else {
            if off >= store.ordered_name_end() {
                return Err(format!("#{i} past the ordered region but not listed"));
            }
            if last.is_some_and(|l| l >= off) {
                return Err(format!("#{i} breaks the name order"));
            }
            last = Some(off);
        }
    }
    // Folder sizes survive a bulk recomputation unchanged.
    let mut again = store.clone();
    again.recompute_folder_sizes();
    if again != *store {
        return Err("recompute_folder_sizes changed the store".into());
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn store_matches_model(ops in prop::collection::vec(op_strategy(), 1..60)) {
        let mut store = Store::new(ColumnConfig::DEFAULT);
        let mut model = Model::default();
        // Start with one root so most operations have something to act on.
        apply(&mut store, &mut model, &Op::InsertRoot("C:".into())).unwrap();
        for (step, op) in ops.iter().enumerate() {
            if let Err(e) = apply(&mut store, &mut model, op).and_then(|()| check(&mut store, &model)) {
                prop_assert!(false, "step {step} {op:?}: {e}");
            }
        }
    }
}
