//! A store rebuilt from its saved columns (the snapshot of M1.7,
//! `index::snapshot`), with the checks that keep a damaged or foreign file
//! from producing a store that panics later.

use super::columns::MetaColumns;
use super::{ColumnConfig, MAX_ENTRIES, NO_PARENT, Store, flags, next_generation};

/// The saved columns of a store. Derived data (live count, roots, parent order
/// breaks, the children index) is recomputed, not saved.
#[derive(Debug, Default)]
pub(crate) struct StoreParts {
    pub(crate) config: ColumnConfig,
    pub(crate) name_offsets: Vec<u32>,
    pub(crate) name_pool: Vec<u8>,
    pub(crate) parents: Vec<u32>,
    pub(crate) flags: Vec<u16>,
    pub(crate) size: Option<Vec<u64>>,
    pub(crate) date_modified: Option<Vec<u64>>,
    pub(crate) date_created: Option<Vec<u64>>,
    pub(crate) date_accessed: Option<Vec<u64>>,
    pub(crate) attributes: Option<Vec<u32>>,
    pub(crate) mft_sequence: Option<Vec<u16>>,
    pub(crate) mft_record: Option<Vec<u32>>,
    pub(crate) ordered_name_end: usize,
    pub(crate) names_out_of_order: Vec<u32>,
    pub(crate) dead_name_bytes: usize,
}

impl Store {
    /// Rebuilds a store from saved columns. Checks every column's length,
    /// every name slot and every parent id, so the result never panics on
    /// access; the error names what did not fit.
    pub(crate) fn from_parts(p: StoreParts) -> Result<Self, &'static str> {
        let n = p.flags.len();
        if n > MAX_ENTRIES {
            return Err("too many entries");
        }
        if p.name_offsets.len() != n || p.parents.len() != n {
            return Err("column lengths differ");
        }
        let optional_ok = |present: bool, enabled: bool, len: Option<usize>| {
            present == enabled && len.is_none_or(|l| l == n)
        };
        let c = p.config;
        if !optional_ok(p.size.is_some(), c.size, p.size.as_ref().map(Vec::len))
            || !optional_ok(
                p.date_modified.is_some(),
                c.date_modified,
                p.date_modified.as_ref().map(Vec::len),
            )
            || !optional_ok(
                p.date_created.is_some(),
                c.date_created,
                p.date_created.as_ref().map(Vec::len),
            )
            || !optional_ok(
                p.date_accessed.is_some(),
                c.date_accessed,
                p.date_accessed.as_ref().map(Vec::len),
            )
            || !optional_ok(
                p.attributes.is_some(),
                c.attributes,
                p.attributes.as_ref().map(Vec::len),
            )
        {
            return Err("optional columns do not match the column settings");
        }
        if p.mft_sequence.as_ref().is_some_and(|col| col.len() != n)
            || p.mft_record.as_ref().is_some_and(|col| col.len() != n)
        {
            return Err("column lengths differ");
        }
        let pool = &p.name_pool;
        if p.ordered_name_end > pool.len() || p.dead_name_bytes > pool.len() {
            return Err("name pool bookkeeping out of range");
        }
        if !p.names_out_of_order.windows(2).all(|w| w[0] < w[1])
            || p.names_out_of_order
                .last()
                .is_some_and(|&id| id as usize >= n)
        {
            return Err("renamed-entry list out of order");
        }

        let mut live = 0;
        let mut breaks = 0;
        let mut roots = Vec::new();
        for id in 0..n {
            let offset = p.name_offsets[id] as usize;
            if !slot_fits(pool, offset) {
                return Err("name outside the name pool");
            }
            let f = p.flags[id];
            let parent = p.parents[id];
            if parent != NO_PARENT && parent as usize >= n {
                return Err("parent id out of range");
            }
            if f & flags::TOMBSTONE != 0 {
                continue;
            }
            live += 1;
            if f & flags::ROOT != 0 {
                if parent != NO_PARENT {
                    return Err("volume root with a parent");
                }
                roots.push(id as u32);
            } else if parent == NO_PARENT {
                return Err("entry without a parent");
            } else if parent as usize > id {
                breaks += 1;
            }
        }

        Ok(Self {
            config: c,
            name_offsets: p.name_offsets,
            name_pool: p.name_pool,
            parents: p.parents,
            flags: p.flags,
            meta: MetaColumns {
                size: p.size,
                date_modified: p.date_modified,
                date_created: p.date_created,
                date_accessed: p.date_accessed,
                attributes: p.attributes,
            },
            mft_sequence: p.mft_sequence,
            mft_record: p.mft_record,
            roots,
            live,
            ordered_name_end: p.ordered_name_end,
            names_out_of_order: p.names_out_of_order,
            dead_name_bytes: p.dead_name_bytes,
            parent_order_breaks: breaks,
            children: None,
            generation: next_generation(),
            changes: None,
        })
    }
}

/// True if a whole name slot (varint length and bytes) starts at `offset`
/// inside `pool`.
fn slot_fits(pool: &[u8], offset: usize) -> bool {
    let Some(&b0) = pool.get(offset) else {
        return false;
    };
    let (header, len) = if b0 < 0x80 {
        (1, usize::from(b0))
    } else {
        let Some(&b1) = pool.get(offset + 1) else {
            return false;
        };
        (2, usize::from(b0 & 0x7F) | (usize::from(b1) << 7))
    };
    offset + header + len <= pool.len()
}
