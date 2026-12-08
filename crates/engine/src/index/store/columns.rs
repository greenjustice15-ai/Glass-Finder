//! Metadata columns: which ones exist, their unknown values, and the
//! struct-of-arrays storage shared by [`Store`](super::Store) and
//! [`StoreBuilder`](super::StoreBuilder).

/// Unknown size or date (Everything uses the same all-ones value in its IPC).
pub const UNKNOWN_U64: u64 = u64::MAX;

/// Unknown attributes (`INVALID_FILE_ATTRIBUTES`).
pub const UNKNOWN_ATTRIBUTES: u32 = u32::MAX;

/// `FILE_ATTRIBUTE_DIRECTORY`.
pub const ATTRIBUTE_DIRECTORY: u32 = 0x10;

/// Which optional columns a store keeps. A disabled column allocates nothing;
/// values written to it are dropped and read back as unknown, the way
/// Everything treats a property it does not index.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ColumnConfig {
    /// File size (and, for folders, the folder size). On by default.
    pub size: bool,
    /// Date modified. On by default.
    pub date_modified: bool,
    /// Date created. Off by default.
    pub date_created: bool,
    /// Date accessed. Off by default.
    pub date_accessed: bool,
    /// File attributes. Off by default.
    pub attributes: bool,
}

impl ColumnConfig {
    /// Everything's defaults: size and date modified.
    pub const DEFAULT: Self = Self {
        size: true,
        date_modified: true,
        date_created: false,
        date_accessed: false,
        attributes: false,
    };

    /// Every optional column.
    pub const ALL: Self = Self {
        size: true,
        date_modified: true,
        date_created: true,
        date_accessed: true,
        attributes: true,
    };

    /// No optional column: names, parents and flags only.
    pub const NONE: Self = Self {
        size: false,
        date_modified: false,
        date_created: false,
        date_accessed: false,
        attributes: false,
    };
}

impl Default for ColumnConfig {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Metadata of one entry. Unknown values are [`UNKNOWN_U64`] and
/// [`UNKNOWN_ATTRIBUTES`]. Dates are FILETIMEs (100 ns ticks since 1601 UTC).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Meta {
    /// Size in bytes. For a folder read from a store, the folder size.
    pub size: u64,
    /// Date modified.
    pub date_modified: u64,
    /// Date created.
    pub date_created: u64,
    /// Date accessed.
    pub date_accessed: u64,
    /// Windows file attributes.
    pub attributes: u32,
}

impl Meta {
    /// Everything unknown.
    pub const UNKNOWN: Self = Self {
        size: UNKNOWN_U64,
        date_modified: UNKNOWN_U64,
        date_created: UNKNOWN_U64,
        date_accessed: UNKNOWN_U64,
        attributes: UNKNOWN_ATTRIBUTES,
    };

    /// Keeps only the values of enabled columns; the rest become unknown.
    pub fn masked(&self, config: ColumnConfig) -> Self {
        Self {
            size: if config.size { self.size } else { UNKNOWN_U64 },
            date_modified: if config.date_modified {
                self.date_modified
            } else {
                UNKNOWN_U64
            },
            date_created: if config.date_created {
                self.date_created
            } else {
                UNKNOWN_U64
            },
            date_accessed: if config.date_accessed {
                self.date_accessed
            } else {
                UNKNOWN_U64
            },
            attributes: if config.attributes {
                self.attributes
            } else {
                UNKNOWN_ATTRIBUTES
            },
        }
    }
}

impl Default for Meta {
    fn default() -> Self {
        Self::UNKNOWN
    }
}

/// Struct-of-arrays metadata: one plain vector per enabled column.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct MetaColumns {
    pub(crate) size: Option<Vec<u64>>,
    pub(crate) date_modified: Option<Vec<u64>>,
    pub(crate) date_created: Option<Vec<u64>>,
    pub(crate) date_accessed: Option<Vec<u64>>,
    pub(crate) attributes: Option<Vec<u32>>,
}

fn column<T>(enabled: bool, capacity: usize) -> Option<Vec<T>> {
    enabled.then(|| Vec::with_capacity(capacity))
}

fn permuted<T: Copy>(col: &Option<Vec<T>>, order: &[u32]) -> Option<Vec<T>> {
    col.as_ref()
        .map(|v| order.iter().map(|&i| v[i as usize]).collect())
}

impl MetaColumns {
    pub(crate) fn new(config: ColumnConfig, capacity: usize) -> Self {
        Self {
            size: column(config.size, capacity),
            date_modified: column(config.date_modified, capacity),
            date_created: column(config.date_created, capacity),
            date_accessed: column(config.date_accessed, capacity),
            attributes: column(config.attributes, capacity),
        }
    }

    pub(crate) fn push(&mut self, m: &Meta) {
        if let Some(v) = &mut self.size {
            v.push(m.size);
        }
        if let Some(v) = &mut self.date_modified {
            v.push(m.date_modified);
        }
        if let Some(v) = &mut self.date_created {
            v.push(m.date_created);
        }
        if let Some(v) = &mut self.date_accessed {
            v.push(m.date_accessed);
        }
        if let Some(v) = &mut self.attributes {
            v.push(m.attributes);
        }
    }

    pub(crate) fn get(&self, i: usize) -> Meta {
        Meta {
            size: self.size.as_ref().map_or(UNKNOWN_U64, |v| v[i]),
            date_modified: self.date_modified.as_ref().map_or(UNKNOWN_U64, |v| v[i]),
            date_created: self.date_created.as_ref().map_or(UNKNOWN_U64, |v| v[i]),
            date_accessed: self.date_accessed.as_ref().map_or(UNKNOWN_U64, |v| v[i]),
            attributes: self
                .attributes
                .as_ref()
                .map_or(UNKNOWN_ATTRIBUTES, |v| v[i]),
        }
    }

    /// The columns reordered so that new row `j` is old row `order[j]`.
    pub(crate) fn permute(&self, order: &[u32]) -> Self {
        Self {
            size: permuted(&self.size, order),
            date_modified: permuted(&self.date_modified, order),
            date_created: permuted(&self.date_created, order),
            date_accessed: permuted(&self.date_accessed, order),
            attributes: permuted(&self.attributes, order),
        }
    }

    pub(crate) fn shrink_to_fit(&mut self) {
        for v in [
            &mut self.size,
            &mut self.date_modified,
            &mut self.date_created,
            &mut self.date_accessed,
        ]
        .into_iter()
        .flatten()
        {
            v.shrink_to_fit();
        }
        if let Some(v) = &mut self.attributes {
            v.shrink_to_fit();
        }
    }
}

/// Heap bytes held by a vector (its capacity, not its length).
pub(crate) fn vec_bytes<T>(v: &Vec<T>) -> usize {
    v.capacity() * std::mem::size_of::<T>()
}

pub(crate) fn opt_vec_bytes<T>(v: &Option<Vec<T>>) -> usize {
    v.as_ref().map_or(0, vec_bytes)
}
