//! Parallel evaluation of a [`Plan`] over the store (ARCHITECTURE 3.3).
//!
//! 1. **Per-query passes** ([`Prep`]): path terms compute folder flags or
//!    folder states in one pass over the folders in parent order (ids
//!    ascending while [`Store::parent_order_intact`], otherwise an explicit
//!    parent-first order computed for the query).
//! 2. **Parallel phase**: ids are split into chunks of [`CHUNK`] entries and
//!    rayon evaluates the plan on each chunk, writing that chunk's words of
//!    the result bitset (no locks). Every node gets a *domain* bitset (the
//!    entries still in question) and returns the subset that matches; AND
//!    narrows the domain child by child, OR evaluates each child only on what
//!    is not matched yet.
//! 3. **Cancellation**: workers check the token before each chunk and the
//!    sequential passes every [`CHUNK`] entries; a cancelled search returns
//!    [`Cancelled`], never a partial result.
//!
//! # Name scan
//!
//! A name node on a dense domain scans the chunk's slice of the name pool
//! (names sit in id order up to `ordered_name_end`, M1.2) for its literal
//! with `memmem`, over the raw bytes or, for case-insensitive letters, over a
//! per-thread ASCII-lowercased copy of the slice. A hit maps back to its
//! entry with a cursor over the offset column and must lie inside that
//! entry's name (varint headers and dead space of renamed entries belong to
//! no name). When diacritics are ignored, names with non-ASCII bytes are also
//! tested one by one (`cafe` must find `café`). Ids listed in
//! `names_out_of_order` are tested one by one. Sparse domains (under 1/32 of
//! the chunk) test their entries one by one instead of scanning.

use super::lex::Kinds;
use super::parse::{NumberProperty, Relation};
use super::plan::{COMPLEX, FULL, NameTerm, PNode, Plan, Prep, Scan, Seed, SeqTerm, with_folded};
use super::result::{CancelToken, Cancelled, ResultSet};
use super::value::UNKNOWN;
use crate::index::store::{EntryId, NO_PARENT, Store, flags, pool_name_header};
use rayon::prelude::*;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

/// Entries per parallel work item.
pub const CHUNK: usize = 1 << 16;
const CHUNK_WORDS: usize = CHUNK / 64;
/// A domain sparser than 1/`SPARSE` of the chunk is tested entry by entry.
const SPARSE: usize = 32;

/// How the name scan searches case-insensitive ASCII literals. Exposed for
/// the measuring example; the default is the faster one measured in M1.3.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScanStrategy {
    /// Lower-case the pool slice into a per-thread buffer, then `memmem`.
    FoldThenMemmem = 0,
    /// Compare `byte | 0x20` of the literal's first and last bytes in blocks
    /// of 32 positions (packed pair), then confirm. The default.
    PackedPair = 1,
}

static STRATEGY: AtomicU8 = AtomicU8::new(ScanStrategy::PackedPair as u8);

/// Chooses the case-insensitive scan (for measurements).
#[doc(hidden)]
pub fn set_scan_strategy(s: ScanStrategy) {
    STRATEGY.store(s as u8, Ordering::Relaxed);
}

fn strategy() -> ScanStrategy {
    if STRATEGY.load(Ordering::Relaxed) == ScanStrategy::FoldThenMemmem as u8 {
        ScanStrategy::FoldThenMemmem
    } else {
        ScanStrategy::PackedPair
    }
}

/// Results of the per-query passes, by index of [`Plan::preps`].
enum Prepared {
    PathFlag {
        seeds: Vec<u64>,
        folders: Vec<u64>,
    },
    PathSeq {
        term: std::sync::Arc<SeqTerm>,
        state: Vec<u8>,
        /// Some name may contain `\` (the pool holds that byte somewhere).
        backslash_names: bool,
    },
    /// One bit per entry (relations).
    Bits(Vec<u64>),
    /// One value per entry, [`UNKNOWN`] where it has none (derived numbers).
    Values(Vec<u64>),
    /// What a `sibling:` template looks up.
    Siblings(SiblingIndex),
}

/// Evaluates a plan. With `within`, only those entries are candidates
/// (refinement); it must describe this store.
pub(crate) fn run(
    store: &Store,
    plan: &Plan,
    within: Option<&ResultSet>,
    cancel: &CancelToken,
) -> Result<ResultSet, Cancelled> {
    let mut prepared = Vec::with_capacity(plan.preps.len());
    for p in &plan.preps {
        let next = prepare(store, p, &prepared, cancel)?;
        prepared.push(next);
    }
    let words = par_eval(
        store,
        &plan.root,
        &prepared,
        within.map(ResultSet::words),
        cancel,
    )?;
    Ok(ResultSet::from_words(
        words,
        store.len(),
        store.generation(),
    ))
}

fn par_eval(
    store: &Store,
    root: &PNode,
    prepared: &[Prepared],
    within: Option<&[u64]>,
    cancel: &CancelToken,
) -> Result<Vec<u64>, Cancelled> {
    let n = store.len();
    let mut words = vec![0u64; n.div_ceil(64)];
    let stopped = AtomicBool::new(false);
    words
        .par_chunks_mut(CHUNK_WORDS)
        .enumerate()
        .for_each(|(ci, out)| {
            if stopped.load(Ordering::Relaxed) || cancel.is_cancelled() {
                stopped.store(true, Ordering::Relaxed);
                return;
            }
            let lo = ci * CHUNK;
            let hi = (lo + CHUNK).min(n);
            let ctx = Ctx {
                store,
                prepared,
                lo,
                hi,
            };
            let mut dom = ctx.live();
            if let Some(w) = within {
                for (d, &x) in dom.iter_mut().zip(&w[lo / 64..]) {
                    *d &= x;
                }
            }
            let r = ctx.eval(root, &dom);
            out.copy_from_slice(&r);
        });
    if stopped.load(Ordering::Relaxed) || cancel.is_cancelled() {
        return Err(Cancelled);
    }
    Ok(words)
}

// ----- per-query passes ------------------------------------------------------

fn prepare(
    store: &Store,
    p: &Prep,
    done: &[Prepared],
    cancel: &CancelToken,
) -> Result<Prepared, Cancelled> {
    match p {
        Prep::Relation { relation, inner } => {
            let matched = par_eval(store, inner, done, None, cancel)?;
            Ok(Prepared::Bits(related(store, *relation, &matched, cancel)?))
        }
        Prep::Derived(property) => Ok(Prepared::Values(derived_values(store, *property, cancel)?)),
        Prep::SiblingTemplate(t) => Ok(Prepared::Siblings(sibling_index(store, t, cancel)?)),
        Prep::PathFlag(seed) => {
            let n = store.len();
            let seeds = match seed {
                Seed::Name(t) => par_eval(store, &PNode::Name(t.clone()), &[], None, cancel)?,
                Seed::Drive(c) => {
                    let mut w = vec![0u64; n.div_ceil(64)];
                    let want = [*c as u8, b':'];
                    for r in store.roots() {
                        if store.name(r).as_bytes().eq_ignore_ascii_case(&want) {
                            set_bit(&mut w, r.index());
                        }
                    }
                    w
                }
            };
            let mut folders = vec![0u64; n.div_ceil(64)];
            let parents = store.parents();
            for_each_folder(store, cancel, |f| {
                let p = parents[f];
                if get_bit(&seeds, f) || (p != NO_PARENT && get_bit(&folders, p as usize)) {
                    set_bit(&mut folders, f);
                }
            })?;
            Ok(Prepared::PathFlag { seeds, folders })
        }
        Prep::PathSeq(term) => {
            let n = store.len();
            let fl = store.flags_column();
            let mut preds = vec![0u8; n];
            let stopped = AtomicBool::new(false);
            preds
                .par_chunks_mut(CHUNK)
                .enumerate()
                .for_each(|(ci, out)| {
                    if cancel.is_cancelled() {
                        stopped.store(true, Ordering::Relaxed);
                        return;
                    }
                    let lo = ci * CHUNK;
                    for (i, slot) in out.iter_mut().enumerate() {
                        let f = fl[lo + i];
                        if f & (flags::FOLDER | flags::TOMBSTONE) == flags::FOLDER {
                            let name = store.name(EntryId::new((lo + i) as u32)).as_bytes();
                            *slot = with_folded(name, term.folding, |w| term.preds(w));
                        }
                    }
                });
            if stopped.load(Ordering::Relaxed) {
                return Err(Cancelled);
            }
            let mut state = vec![0u8; n];
            let parents = store.parents();
            for_each_folder(store, cancel, |f| {
                let p = parents[f];
                let ps = if p == NO_PARENT { 0 } else { state[p as usize] };
                state[f] = if preds[f] & COMPLEX != 0 {
                    let name = store.name(EntryId::new(f as u32)).as_bytes();
                    with_folded(name, term.folding, |w| term.step_general(ps, w))
                } else {
                    term.step(ps, preds[f])
                };
            })?;
            // Names with `\` need the general step; NTFS never has them, so
            // one SIMD pass over the pool usually lets files skip the check.
            // (A header byte equal to `\` only costs the fast path.)
            let backslash_names = store
                .name_pool()
                .par_chunks(1 << 20)
                .any(|c| memchr::memchr(b'\\', c).is_some());
            Ok(Prepared::PathSeq {
                term: term.clone(),
                state,
                backslash_names,
            })
        }
    }
}

/// Entries related to the `matched` ones (live entries only).
fn related(
    store: &Store,
    relation: Relation,
    matched: &[u64],
    cancel: &CancelToken,
) -> Result<Vec<u64>, Cancelled> {
    let n = store.len();
    let parents = store.parents();
    let fl = store.flags_column();
    let live = |i: usize| fl[i] & flags::TOMBSTONE == 0;
    let parent = |i: usize| (parents[i] != NO_PARENT).then_some(parents[i] as usize);
    let mut out = vec![0u64; n.div_ceil(64)];
    match relation {
        Relation::Parent => {
            fill_bits(&mut out, n, |i| {
                live(i) && parent(i).is_some_and(|p| get_bit(matched, p))
            });
        }
        Relation::Ancestor => {
            // Folders under a match (the match included).
            let mut under = vec![0u64; n.div_ceil(64)];
            for_each_folder(store, cancel, |f| {
                if get_bit(matched, f) || parent(f).is_some_and(|p| get_bit(&under, p)) {
                    set_bit(&mut under, f);
                }
            })?;
            fill_bits(&mut out, n, |i| {
                live(i) && parent(i).is_some_and(|p| get_bit(&under, p))
            });
        }
        Relation::Child => {
            for_each_bit(matched, |i| {
                if let Some(p) = parent(i) {
                    set_bit(&mut out, p);
                }
            });
        }
        Relation::Descendant => {
            for_each_bit(matched, |i| {
                let mut p = parent(i);
                while let Some(q) = p {
                    if get_bit(&out, q) {
                        break;
                    }
                    set_bit(&mut out, q);
                    p = parent(q);
                }
            });
        }
        Relation::Sibling => {
            // Matching children per folder, capped at 2.
            let mut count = vec![0u8; n];
            for_each_bit(matched, |i| {
                if let Some(p) = parent(i) {
                    count[p] = (count[p] + 1).min(2);
                }
            });
            fill_bits(&mut out, n, |i| {
                live(i) && parent(i).is_some_and(|p| count[p] > u8::from(get_bit(matched, i)))
            });
        }
    }
    if cancel.is_cancelled() {
        return Err(Cancelled);
    }
    Ok(out)
}

/// Sets bit `i` of `out` for every `i < n` where `f(i)` holds, in parallel.
fn fill_bits(out: &mut [u64], n: usize, f: impl Fn(usize) -> bool + Sync) {
    out.par_chunks_mut(CHUNK_WORDS)
        .enumerate()
        .for_each(|(ci, words)| {
            for (wi, w) in words.iter_mut().enumerate() {
                let base = ci * CHUNK + wi * 64;
                let mut bits = 0u64;
                for j in 0..64.min(n.saturating_sub(base)) {
                    bits |= u64::from(f(base + j)) << j;
                }
                *w = bits;
            }
        });
}

/// Calls `f` for every set bit.
fn for_each_bit(words: &[u64], mut f: impl FnMut(usize)) {
    for (wi, &w) in words.iter().enumerate() {
        let mut w = w;
        while w != 0 {
            let b = w.trailing_zeros() as usize;
            w &= w - 1;
            f(wi * 64 + b);
        }
    }
}

/// UTF-16 length of WTF-8 text: one unit per character, two for those
/// outside the BMP (4-byte sequences).
pub(crate) fn utf16_len(bytes: &[u8]) -> u64 {
    bytes
        .iter()
        .map(|&b| u64::from(b & 0xC0 != 0x80) + u64::from(b >= 0xF0))
        .sum()
}

/// The values of a derived number that needs a pass over the store
/// ([`NumberProperty::needs_pass`]), per id; [`UNKNOWN`] where an entry has
/// none.
pub(crate) fn derived_values(
    store: &Store,
    property: NumberProperty,
    cancel: &CancelToken,
) -> Result<Vec<u64>, Cancelled> {
    match property {
        NumberProperty::ChildCount(k) => counted(store, k, false, cancel),
        NumberProperty::DescendantCount(k) => counted(store, k, true, cancel),
        NumberProperty::SiblingCount(k) => {
            // A parent's children of the kind, less the entry itself; the
            // roots are siblings of each other (Everything, M3.2c).
            let children = counted(store, k, false, cancel)?;
            let parents = store.parents();
            let fl = store.flags_column();
            let of_kind = |i: usize| {
                let folder = fl[i] & flags::FOLDER != 0;
                match k {
                    Kinds::All => true,
                    Kinds::Files => !folder,
                    Kinds::Folders => folder,
                }
            };
            let roots = store.roots().filter(|r| of_kind(r.index())).count() as u64;
            Ok((0..store.len())
                .into_par_iter()
                .map(|i| {
                    let p = parents[i];
                    if fl[i] & flags::TOMBSTONE != 0 {
                        return UNKNOWN;
                    }
                    let me = u64::from(of_kind(i));
                    if p == NO_PARENT {
                        return roots - me;
                    }
                    children[p as usize] - me
                })
                .collect())
        }
        _ => Ok((0..store.len())
            .into_par_iter()
            .map(|i| direct(store, i, property))
            .collect()),
    }
}

/// A derived number that needs no pass over the store: computed for one
/// live entry from its name, its ancestors or the MFT columns.
pub(crate) fn direct(store: &Store, id: usize, property: NumberProperty) -> u64 {
    let parents = store.parents();
    let name_len = |i: usize| utf16_len(store.name(EntryId::new(i as u32)).as_bytes());
    let name_bytes = |i: usize| store.name(EntryId::new(i as u32)).as_bytes().len() as u64;
    let frn = |i: usize| match store.mft_record_column() {
        Some(records) => {
            let seq = store.mft_sequence_column().map_or(0, |s| s[i]);
            u64::from(seq) << 48 | u64::from(records[i])
        }
        None => UNKNOWN,
    };
    match property {
        NumberProperty::NameLength => name_len(id),
        NumberProperty::Depth => {
            let mut d = 0;
            let mut p = parents[id];
            while p != NO_PARENT {
                d += 1;
                p = parents[p as usize];
            }
            d
        }
        NumberProperty::PathLength => {
            let mut len = name_len(id);
            let mut p = parents[id];
            while p != NO_PARENT {
                len += name_len(p as usize) + 1;
                p = parents[p as usize];
            }
            len
        }
        NumberProperty::NameBytes => name_bytes(id),
        NumberProperty::PathBytes => {
            let mut len = name_bytes(id);
            let mut p = parents[id];
            while p != NO_PARENT {
                len += name_bytes(p as usize) + 1;
                p = parents[p as usize];
            }
            len
        }
        NumberProperty::FileId => frn(id),
        NumberProperty::ParentFileId => match parents[id] {
            NO_PARENT => UNKNOWN,
            p => frn(p as usize),
        },
        _ => UNKNOWN,
    }
}

/// A count for every folder ([`UNKNOWN`] for files and tombstones): the
/// children, or with `descendants` all entries below it, of the given kind.
fn counted(
    store: &Store,
    kinds: Kinds,
    descendants: bool,
    cancel: &CancelToken,
) -> Result<Vec<u64>, Cancelled> {
    let parents = store.parents();
    let fl = store.flags_column();
    let live = |i: usize| fl[i] & flags::TOMBSTONE == 0;
    let folder = |i: usize| fl[i] & flags::FOLDER != 0;
    let mut v: Vec<u64> = (0..store.len())
        .into_par_iter()
        .map(|i| if live(i) && folder(i) { 0 } else { UNKNOWN })
        .collect();
    for (i, &p) in parents.iter().enumerate() {
        let kind_ok = match kinds {
            Kinds::All => true,
            Kinds::Files => !folder(i),
            Kinds::Folders => folder(i),
        };
        if p != NO_PARENT && kind_ok && live(i) {
            v[p as usize] += 1;
        }
    }
    if descendants {
        let mut order = Vec::new();
        for_each_folder(store, cancel, |f| order.push(f))?;
        for &f in order.iter().rev() {
            let p = parents[f];
            if p != NO_PARENT {
                v[p as usize] += v[f];
            }
        }
    }
    if cancel.is_cancelled() {
        return Err(Cancelled);
    }
    Ok(v)
}

/// What the `sibling:` template test looks up: the live entries of the
/// term's kinds by hash of (parent, folded name), sorted, for literal
/// expansions; for expansions with wildcards, by (parent, folded name), so
/// the siblings that start with an expansion's literal prefix are a range.
struct SiblingIndex {
    table: Vec<(u64, u32)>,
    sorted: Vec<(u32, Box<[u8]>, u32)>,
}

/// A fast hash of a parent id and a folded name (word at a time, as
/// `FxHash` does); collisions are resolved by comparing the names.
fn sibling_key(parent: u32, folded: &[u8]) -> u64 {
    const K: u64 = 0x517c_c1b7_2722_0a95;
    let mut h = u64::from(parent).wrapping_mul(K);
    let (words, rest) = folded.as_chunks::<8>();
    for &w in words {
        h = (h.rotate_left(5) ^ u64::from_le_bytes(w)).wrapping_mul(K);
    }
    for &b in rest {
        h = (h.rotate_left(5) ^ u64::from(b)).wrapping_mul(K);
    }
    (h.rotate_left(5) ^ folded.len() as u64).wrapping_mul(K)
}

fn kinds_ok(fl: u16, kinds: Kinds) -> bool {
    let folder = fl & flags::FOLDER != 0;
    match kinds {
        Kinds::All => true,
        Kinds::Files => !folder,
        Kinds::Folders => folder,
    }
}

/// The pass of a `sibling:` template: the index its per-entry test uses.
/// Literal templates hash the live entries of the kinds that can match;
/// templates with wildcards sort them by folder and folded name. Both are
/// O(n log n).
fn sibling_index(
    store: &Store,
    t: &super::plan::SiblingTemplateTerm,
    cancel: &CancelToken,
) -> Result<SiblingIndex, Cancelled> {
    let n = store.len();
    let parents = store.parents();
    let fl = store.flags_column();
    let wanted = |i: usize| {
        parents[i] != NO_PARENT && fl[i] & flags::TOMBSTONE == 0 && kinds_ok(fl[i], t.kinds)
    };
    let mut index = SiblingIndex {
        table: Vec::new(),
        sorted: Vec::new(),
    };
    let folding = t.spec.folding();
    if t.spec.wildcards {
        index.sorted = (0..n)
            .into_par_iter()
            .filter(|&i| wanted(i))
            .map_init(Vec::new, |buf, i| {
                buf.clear();
                let name = store.name(EntryId::new(i as u32));
                super::text::fold_bytes_into(name.as_bytes(), folding, buf);
                (parents[i], buf.as_slice().into(), i as u32)
            })
            .collect();
        index.sorted.par_sort_unstable();
    } else {
        // Every expansion starts and ends with the template's literal ends,
        // so only names with them can be found: `$stem:.raw` hashes the
        // `.raw` files only.
        let (head, tail) = t.template.literal_ends();
        let fold = |s: &str| {
            super::text::fold_str(&super::text::strip_literal_marks(s), folding).into_bytes()
        };
        let (head, tail) = (fold(head), fold(tail));
        index.table = (0..n)
            .into_par_iter()
            .filter(|&i| wanted(i))
            .map_init(Vec::new, |buf, i| {
                buf.clear();
                let name = store.name(EntryId::new(i as u32));
                super::text::fold_bytes_into(name.as_bytes(), folding, buf);
                let fits = buf.len() >= head.len() + tail.len()
                    && buf.starts_with(&head)
                    && buf.ends_with(&tail);
                fits.then(|| (sibling_key(parents[i], buf), i as u32))
            })
            .flatten()
            .collect();
        index.table.par_sort_unstable();
    }
    if cancel.is_cancelled() {
        return Err(Cancelled);
    }
    Ok(index)
}

/// Buffers for [`sibling_hit`], reused across the entries of a chunk.
#[derive(Default)]
struct SiblingBufs {
    needle: Vec<u8>,
    name: Vec<u8>,
}

/// True if entry `i` has a sibling of the term's kinds whose whole name
/// matches the template expanded for `i`.
fn sibling_hit(
    store: &Store,
    t: &super::plan::SiblingTemplateTerm,
    index: &SiblingIndex,
    i: usize,
    bufs: &mut SiblingBufs,
) -> bool {
    let parents = store.parents();
    let p = parents[i];
    if p == NO_PARENT {
        return false;
    }
    let name = |c: u32| store.name(EntryId::new(c));
    let folding = t.spec.folding();
    let text = t.template.expand(store, EntryId::new(i as u32), false);
    if t.spec.wildcards {
        // The siblings that start with the expansion's text before its
        // first wildcard; the pattern is compiled only when there are some.
        bufs.needle.clear();
        let extended = t.spec.extended_wildcards;
        let mut chars = text.chars();
        while let Some(c) = chars.next() {
            let c = match c {
                super::text::LITERAL_MARK => match chars.next() {
                    Some(n) => n,
                    None => break,
                },
                '*' | '?' => break,
                '#' | '[' if extended => break,
                c => c,
            };
            for f in super::text::fold_char(c, folding) {
                bufs.needle
                    .extend_from_slice(f.encode_utf8(&mut [0; 4]).as_bytes());
            }
        }
        let prefix = bufs.needle.as_slice();
        let lo = index
            .sorted
            .partition_point(|(q, f, _)| (*q, f.as_ref()) < (p, prefix));
        let mut candidates = index.sorted[lo..]
            .iter()
            .take_while(|(q, f, _)| *q == p && f.starts_with(prefix))
            .filter(|(_, _, c)| *c as usize != i)
            .peekable();
        if candidates.peek().is_none() {
            return false;
        }
        let pattern = super::parse::TextSpec {
            text,
            ..t.spec.clone()
        }
        .pattern();
        return candidates.any(|(_, f, _)| pattern.is_match(f));
    }
    bufs.needle.clear();
    for c in text.chars().filter(|&c| c != super::text::LITERAL_MARK) {
        for f in super::text::fold_char(c, folding) {
            bufs.needle
                .extend_from_slice(f.encode_utf8(&mut [0; 4]).as_bytes());
        }
    }
    let key = sibling_key(p, &bufs.needle);
    let lo = index.table.partition_point(|&(h, _)| h < key);
    index.table[lo..]
        .iter()
        .take_while(|&&(h, _)| h == key)
        .any(|&(_, c)| {
            c as usize != i && parents[c as usize] == p && {
                bufs.name.clear();
                super::text::fold_bytes_into(name(c).as_bytes(), folding, &mut bufs.name);
                bufs.name == bufs.needle
            }
        })
}

/// Calls `f` for every live folder, parents before children.
fn for_each_folder(
    store: &Store,
    cancel: &CancelToken,
    mut f: impl FnMut(usize),
) -> Result<(), Cancelled> {
    let fl = store.flags_column();
    let live_folder = |i: usize| fl[i] & (flags::FOLDER | flags::TOMBSTONE) == flags::FOLDER;
    if store.parent_order_intact() {
        for (ci, block) in fl.chunks(CHUNK).enumerate() {
            if cancel.is_cancelled() {
                return Err(Cancelled);
            }
            for (bi, b) in block.chunks(64).enumerate() {
                let mut bits = 0u64;
                for (j, &x) in b.iter().enumerate() {
                    bits |= u64::from(x & (flags::FOLDER | flags::TOMBSTONE) == flags::FOLDER) << j;
                }
                let base = ci * CHUNK + bi * 64;
                while bits != 0 {
                    let j = bits.trailing_zeros() as usize;
                    bits &= bits - 1;
                    f(base + j);
                }
            }
        }
        return Ok(());
    }
    // Parent order broken (a folder moved under a newer one): visit each
    // folder after its ancestors with an explicit order.
    let parents = store.parents();
    let mut done = vec![false; fl.len()];
    let mut stack = Vec::new();
    for id in 0..fl.len() {
        if id % CHUNK == 0 && cancel.is_cancelled() {
            return Err(Cancelled);
        }
        if !live_folder(id) || done[id] {
            continue;
        }
        let mut e = id as u32;
        while e != NO_PARENT && !done[e as usize] {
            stack.push(e);
            e = parents[e as usize];
        }
        while let Some(x) = stack.pop() {
            done[x as usize] = true;
            f(x as usize);
        }
    }
    Ok(())
}

// ----- chunk evaluation ------------------------------------------------------

struct Ctx<'a> {
    store: &'a Store,
    prepared: &'a [Prepared],
    lo: usize,
    hi: usize,
}

impl Ctx<'_> {
    fn words(&self) -> usize {
        (self.hi - self.lo).div_ceil(64)
    }

    fn zeros(&self) -> Vec<u64> {
        vec![0; self.words()]
    }

    fn name(&self, id: usize) -> &[u8] {
        self.store.name(EntryId::new(id as u32)).as_bytes()
    }

    /// Live entries of the chunk.
    fn live(&self) -> Vec<u64> {
        self.flag_test(flags::TOMBSTONE, 0)
    }

    fn flag_test(&self, mask: u16, value: u16) -> Vec<u64> {
        let fl = &self.store.flags_column()[self.lo..self.hi];
        let mut out = self.zeros();
        for (w, chunk) in out.iter_mut().zip(fl.chunks(64)) {
            let mut bits = 0u64;
            for (j, &f) in chunk.iter().enumerate() {
                bits |= u64::from(f & mask == value) << j;
            }
            *w = bits;
        }
        out
    }

    fn eval(&self, node: &PNode, dom: &[u64]) -> Vec<u64> {
        match node {
            PNode::All => dom.to_vec(),
            PNode::Nothing => self.zeros(),
            PNode::Number { property, values } if property.is_derived() => {
                self.per_entry(dom, |id| values.contains(direct(self.store, id, *property)))
            }
            PNode::Number { property, values } => match property.column(self.store) {
                Some(col) => self.per_entry(dom, |id| values.contains(col[id])),
                None if values.matches_unknown() => dom.to_vec(),
                None => self.zeros(),
            },
            PNode::Attributes(t) => match self.store.attributes_column() {
                Some(col) => self.per_entry(dom, |id| t.matches(known_attributes(col[id]))),
                None => self.zeros(),
            },
            PNode::DatePart {
                property,
                part,
                values,
                offsets,
            } => match property.column(self.store) {
                Some(col) => {
                    self.per_entry(dom, |id| values.contains(offsets.part(col[id], *part)))
                }
                None if values.matches_unknown() => dom.to_vec(),
                None => self.zeros(),
            },
            PNode::Stem(t) => {
                let fl = self.store.flags_column();
                self.per_entry(dom, |id| {
                    t.matches(self.name(id), fl[id] & flags::FOLDER != 0)
                })
            }
            PNode::SiblingTemplate { prep, term } => {
                let Prepared::Siblings(index) = &self.prepared[*prep] else {
                    unreachable!("plan index points at a sibling pass")
                };
                let mut bufs = SiblingBufs::default();
                self.per_entry(dom, |i| sibling_hit(self.store, term, index, i, &mut bufs))
            }
            PNode::Bits(i) => {
                let Prepared::Bits(bits) = &self.prepared[*i] else {
                    unreachable!("plan index points at a relation pass")
                };
                dom.iter()
                    .zip(&bits[self.lo / 64..])
                    .map(|(d, b)| d & b)
                    .collect()
            }
            PNode::Derived { prep, values } => {
                let Prepared::Values(v) = &self.prepared[*prep] else {
                    unreachable!("plan index points at a derived number pass")
                };
                self.per_entry(dom, |id| values.contains(v[id]))
            }
            PNode::Extension(m) => {
                let fl = self.store.flags_column();
                self.per_entry(dom, |id| {
                    m.matches(self.name(id), fl[id] & flags::FOLDER != 0)
                })
            }
            PNode::Flags { mask, value } => {
                let mut r = self.flag_test(*mask, *value);
                and_assign(&mut r, dom);
                r
            }
            PNode::Name(t) => self.eval_name(t, dom),
            PNode::Regex(r) => self.per_entry(dom, |id| {
                if r.path {
                    with_path(self.store, id, |p| r.regex.is_match(p))
                } else {
                    r.regex.is_match(self.name(id))
                }
            }),
            PNode::PathFlag(i) => {
                let Prepared::PathFlag { seeds, folders } = &self.prepared[*i] else {
                    unreachable!("plan index points at a path flag pass")
                };
                let parents = self.store.parents();
                self.per_entry(dom, |id| {
                    let p = parents[id];
                    get_bit(seeds, id) || (p != NO_PARENT && get_bit(folders, p as usize))
                })
            }
            PNode::PathSeq(i) => {
                let Prepared::PathSeq {
                    term,
                    state,
                    backslash_names,
                } = &self.prepared[*i]
                else {
                    unreachable!("plan index points at a path sequence pass")
                };
                self.eval_path_seq(term, state, *backslash_names, dom)
            }
            PNode::PathGeneric(t) => self.per_entry(dom, |id| {
                with_path(self.store, id, |p| {
                    with_folded(p, t.pattern.folding(), |h| t.pattern.is_match(h))
                })
            }),
            PNode::Not(x) => {
                let r = self.eval(x, dom);
                dom.iter().zip(&r).map(|(d, x)| d & !x).collect()
            }
            PNode::And(xs) => {
                let mut cur = dom.to_vec();
                for x in xs {
                    if is_zero(&cur) {
                        break;
                    }
                    cur = self.eval(x, &cur);
                }
                cur
            }
            PNode::Or(xs) => {
                let mut acc = self.zeros();
                let mut rest = dom.to_vec();
                for x in xs {
                    if is_zero(&rest) {
                        break;
                    }
                    let r = self.eval(x, &rest);
                    for ((a, s), x) in acc.iter_mut().zip(rest.iter_mut()).zip(&r) {
                        *a |= x;
                        *s &= !x;
                    }
                }
                acc
            }
        }
    }

    /// Tests each domain entry with `f` (ids are store indices).
    fn per_entry(&self, dom: &[u64], mut f: impl FnMut(usize) -> bool) -> Vec<u64> {
        let mut out = self.zeros();
        for (wi, &w) in dom.iter().enumerate() {
            let mut w = w;
            let mut bits = 0u64;
            while w != 0 {
                let b = w.trailing_zeros();
                w &= w - 1;
                if f(self.lo + wi * 64 + b as usize) {
                    bits |= 1 << b;
                }
            }
            out[wi] = bits;
        }
        out
    }

    fn eval_path_seq(
        &self,
        term: &SeqTerm,
        state: &[u8],
        backslash_names: bool,
        dom: &[u64],
    ) -> Vec<u64> {
        let fl = self.store.flags_column();
        let parents = self.store.parents();
        let last = term.k() - 1;
        self.per_entry(dom, |id| {
            if fl[id] & flags::FOLDER != 0 {
                return state[id] & FULL != 0;
            }
            let p = parents[id];
            let ps = if p == NO_PARENT { 0 } else { state[p as usize] };
            if ps & FULL != 0 {
                return true;
            }
            if !backslash_names && ps >> last & 1 == 0 {
                return false;
            }
            let name = self.name(id);
            if backslash_names && memchr::memchr(b'\\', name).is_some() {
                return with_folded(name, term.folding, |w| term.step_general(ps, w) & FULL != 0);
            }
            ps >> last & 1 != 0
                && with_folded(name, term.folding, |w| w.starts_with(term.seg(term.k())))
        })
    }

    fn eval_name(&self, t: &NameTerm, dom: &[u64]) -> Vec<u64> {
        let count: usize = dom.iter().map(|w| w.count_ones() as usize).sum();
        if count == 0 {
            return self.zeros();
        }
        let dense = count * SPARSE >= self.hi - self.lo;
        if !dense || matches!(t.scan, Scan::Every) {
            return self.per_entry(dom, |id| t.matches(self.name(id)));
        }
        let mut out = self.zeros();
        let store = self.store;
        let ooo = store.names_out_of_order();
        let ooo_lo = ooo.partition_point(|&i| (i as usize) < self.lo);
        let ooo_hi = ooo.partition_point(|&i| (i as usize) < self.hi);
        let chunk_ooo = &ooo[ooo_lo..ooo_hi];
        if let Some(cursor) = Cursor::new(store, self.lo, self.hi, chunk_ooo) {
            let mut cursor = cursor;
            if let Scan::Ascii { lit, non_ascii } = &t.scan {
                self.scan_ascii(t, lit, &mut cursor, dom, &mut out);
                if *non_ascii {
                    self.scan_non_ascii(t, &mut cursor, dom, &mut out);
                }
            } else {
                self.scan_non_ascii(t, &mut cursor, dom, &mut out);
            }
        }
        for &id in chunk_ooo {
            let id = id as usize;
            let b = id - self.lo;
            if get_bit(dom, b) && t.matches(self.name(id)) {
                set_bit(&mut out, b);
            }
        }
        out
    }

    /// Phase A: pool hits of the ASCII literal.
    fn scan_ascii(
        &self,
        t: &NameTerm,
        lit: &super::plan::Literal,
        cur: &mut Cursor<'_>,
        dom: &[u64],
        out: &mut [u64],
    ) {
        let pool = self.store.name_pool();
        let (start, end) = (cur.region_start, cur.region_end);
        let nl = lit.bytes.len();
        let mut visit = |hay: &[u8], find: &dyn Fn(&[u8]) -> Option<usize>| {
            let mut pos = 0usize;
            while pos + nl <= hay.len() {
                let Some(rel) = find(&hay[pos..]) else { break };
                let p = start + pos + rel;
                let c = cur.locate(p);
                let (ns, ne) = cur.span(c);
                if p < ns {
                    pos = ns - start;
                    continue;
                }
                if p + nl > ne {
                    pos = ne.max(p + 1) - start;
                    continue;
                }
                let b = c - self.lo;
                if get_bit(dom, b) && !get_bit(out, b) {
                    if t.exact || t.matches(&pool[ns..ne]) {
                        set_bit(out, b);
                        pos = ne - start;
                    } else {
                        pos = p + 1 - start;
                    }
                } else {
                    pos = ne - start;
                }
            }
        };
        if !lit.ascii_fold {
            visit(&pool[start..end], &|h| lit.finder.find(h));
            return;
        }
        match strategy() {
            ScanStrategy::FoldThenMemmem => {
                thread_local! {
                    static FOLDED: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
                }
                FOLDED.with(|b| {
                    let mut buf = b.take();
                    buf.clear();
                    buf.extend(pool[start..end].iter().map(u8::to_ascii_lowercase));
                    visit(&buf, &|h| lit.finder.find(h));
                    b.replace(buf);
                });
            }
            ScanStrategy::PackedPair => {
                visit(&pool[start..end], &|h| packed_pair_find(h, &lit.bytes));
            }
        }
    }

    /// Phase B: every name with a non-ASCII byte.
    fn scan_non_ascii(&self, t: &NameTerm, cur: &mut Cursor<'_>, dom: &[u64], out: &mut [u64]) {
        let pool = self.store.name_pool();
        let (start, end) = (cur.region_start, cur.region_end);
        cur.reset();
        let mut pos = start;
        while pos < end {
            let Some(rel) = find_non_ascii(&pool[pos..end]) else {
                break;
            };
            let p = pos + rel;
            let c = cur.locate(p);
            let (ns, ne) = cur.span(c);
            if p < ns {
                pos = ns;
                continue;
            }
            if p >= ne {
                pos = p + 1;
                continue;
            }
            let b = c - self.lo;
            if get_bit(dom, b) && !get_bit(out, b) && t.matches(&pool[ns..ne]) {
                set_bit(out, b);
            }
            pos = ne;
        }
    }
}

/// Maps pool positions to the in-order entry whose slot starts at or before
/// them, for one chunk.
struct Cursor<'a> {
    offsets: &'a [u32],
    pool: &'a [u8],
    /// In-order ids of the chunk when some of its ids are out of order;
    /// `None`: all of `lo..hi` are in order.
    list: Option<Vec<u32>>,
    lo: usize,
    hi: usize,
    /// Index of the current position (into `lo..hi` or `list`).
    at: usize,
    region_start: usize,
    region_end: usize,
}

impl<'a> Cursor<'a> {
    fn new(store: &'a Store, lo: usize, hi: usize, chunk_ooo: &[u32]) -> Option<Self> {
        let offsets = store.name_offsets();
        let ooo = store.names_out_of_order();
        let list = if chunk_ooo.is_empty() {
            None
        } else {
            Some(
                (lo as u32..hi as u32)
                    .filter(|id| chunk_ooo.binary_search(id).is_err())
                    .collect::<Vec<u32>>(),
            )
        };
        let first = match &list {
            None => lo,
            Some(l) => *l.first()? as usize,
        };
        if first >= hi {
            return None;
        }
        // The first in-order id at or after `hi` bounds the region.
        let mut next = hi;
        while next < offsets.len() && ooo.binary_search(&(next as u32)).is_ok() {
            next += 1;
        }
        let region_end = if next < offsets.len() {
            offsets[next] as usize
        } else {
            store.ordered_name_end()
        };
        Some(Self {
            offsets,
            pool: store.name_pool(),
            list,
            lo,
            hi,
            at: 0,
            region_start: offsets[first] as usize,
            region_end,
        })
    }

    fn reset(&mut self) {
        self.at = 0;
    }

    fn len(&self) -> usize {
        self.list.as_ref().map_or(self.hi - self.lo, Vec::len)
    }

    fn id(&self, i: usize) -> usize {
        match &self.list {
            None => self.lo + i,
            Some(l) => l[i] as usize,
        }
    }

    fn offset(&self, i: usize) -> usize {
        self.offsets[self.id(i)] as usize
    }

    /// The in-order id whose slot starts at or before `p` (positions only
    /// grow between resets).
    fn locate(&mut self, p: usize) -> usize {
        let len = self.len();
        if self.at + 1 < len && self.offset(self.at + 1) <= p {
            // Gallop forward, then binary search.
            let mut step = 1;
            let mut hi = self.at + 1;
            while hi + step < len && self.offset(hi + step) <= p {
                hi += step;
                step *= 2;
            }
            let upper = (hi + step).min(len);
            let mut lo = hi;
            let mut up = upper;
            while lo + 1 < up {
                let mid = (lo + up) / 2;
                if self.offset(mid) <= p {
                    lo = mid;
                } else {
                    up = mid;
                }
            }
            self.at = lo;
        }
        self.id(self.at)
    }

    /// Byte range of an entry's name in the pool.
    fn span(&self, id: usize) -> (usize, usize) {
        let off = self.offsets[id] as usize;
        let (h, len) = pool_name_header(self.pool, off);
        (off + h, off + h + len)
    }
}

/// First byte of `h` that is not ASCII.
fn find_non_ascii(h: &[u8]) -> Option<usize> {
    let mut i = 0;
    while i + 32 <= h.len() && h[i..i + 32].is_ascii() {
        i += 32;
    }
    h[i..].iter().position(|&b| b >= 0x80).map(|r| i + r)
}

/// Case-insensitive search for a lower-case ASCII needle: candidates where
/// the first and last bytes match (`| 0x20` for letters), 32 positions at a
/// time, then a full comparison.
fn packed_pair_find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    let n = needle.len();
    if n == 0 {
        return Some(0);
    }
    if hay.len() < n {
        return None;
    }
    let d = n - 1;
    let m0 = if needle[0].is_ascii_alphabetic() {
        0x20
    } else {
        0
    };
    let m1 = if needle[d].is_ascii_alphabetic() {
        0x20
    } else {
        0
    };
    let (c0, c1) = (needle[0], needle[d]);
    let last = hay.len() - n; // last candidate start
    let confirm = |i: usize| hay[i..i + n].eq_ignore_ascii_case(needle);
    let mut i = 0;
    while i + 32 <= last + 1 {
        let a: &[u8; 32] = hay[i..i + 32].try_into().ok()?;
        let b: &[u8; 32] = hay[i + d..i + d + 32].try_into().ok()?;
        let mut mask = 0u32;
        for j in 0..32 {
            mask |= u32::from(((a[j] | m0) == c0) & ((b[j] | m1) == c1)) << j;
        }
        while mask != 0 {
            let j = mask.trailing_zeros() as usize;
            if confirm(i + j) {
                return Some(i + j);
            }
            mask &= mask - 1;
        }
        i += 32;
    }
    (i..=last).find(|&k| confirm(k))
}

/// Runs `f` on an entry's full path (WTF-8), using a per-thread buffer.
fn with_path<R>(store: &Store, id: usize, f: impl FnOnce(&[u8]) -> R) -> R {
    thread_local! {
        static PATH: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    PATH.with(|b| {
        let mut buf = b.take();
        buf.clear();
        store.full_path_into(EntryId::new(id as u32), &mut buf);
        let r = f(&buf);
        b.replace(buf);
        r
    })
}

fn get_bit(w: &[u64], i: usize) -> bool {
    w[i / 64] >> (i % 64) & 1 != 0
}

fn set_bit(w: &mut [u64], i: usize) {
    w[i / 64] |= 1 << (i % 64);
}

/// A stored attributes value; `None` when unknown.
fn known_attributes(a: u32) -> Option<u32> {
    (a != crate::index::store::UNKNOWN_ATTRIBUTES).then_some(a)
}

fn and_assign(a: &mut [u64], b: &[u64]) {
    for (x, y) in a.iter_mut().zip(b) {
        *x &= y;
    }
}

fn is_zero(w: &[u64]) -> bool {
    w.iter().all(|&x| x == 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packed_pair_matches_naive_search() {
        let hay = b"xxReport.PDF yy rEpOrT__ report".repeat(5);
        for needle in [&b"report"[..], b"pdf", b"r", b"t__", b".pdf y", b"zz"] {
            let naive = hay
                .windows(needle.len())
                .position(|w| w.eq_ignore_ascii_case(needle));
            assert_eq!(packed_pair_find(&hay, needle), naive, "{needle:?}");
            for start in 0..hay.len() {
                let naive = hay[start..]
                    .windows(needle.len())
                    .position(|w| w.eq_ignore_ascii_case(needle));
                assert_eq!(packed_pair_find(&hay[start..], needle), naive);
            }
        }
        assert_eq!(packed_pair_find(b"ab", b"abc"), None);
        // `@` (0x40) must not match backtick (0x60): no `| 0x20` on non-letters.
        assert_eq!(packed_pair_find(b"`x@x", b"@x"), Some(2));
    }

    #[test]
    fn non_ascii_finder() {
        let mut v = vec![b'a'; 100];
        assert_eq!(find_non_ascii(&v), None);
        v[70] = 0xC3;
        assert_eq!(find_non_ascii(&v), Some(70));
        assert_eq!(find_non_ascii(&v[71..]), None);
    }
}
