//! Between the engine's record states and the protocol's wire records.

use gf_engine::index::store::{Meta, NameBuf};
use gf_engine::source::ntfs::FileReference;
use gf_engine::source::ntfs::entries::{LinkName, RecordChange, RecordState};
use gf_protocol::{Change, Record, RecordName};

/// A record state as sent on the pipe.
pub fn to_wire(s: &RecordState) -> Record {
    Record {
        record: s.record,
        sequence: s.sequence,
        folder: s.folder,
        size: s.meta.size,
        modified: s.meta.date_modified,
        created: s.meta.date_created,
        accessed: s.meta.date_accessed,
        attributes: s.meta.attributes,
        names: s
            .names
            .iter()
            .map(|n| RecordName {
                parent: n.parent.to_u64(),
                name: n.name.as_bytes().to_vec(),
            })
            .collect(),
    }
}

/// A wire record as a record state. Names that are not valid (WTF-8, no
/// separators, not empty) are dropped.
pub fn from_wire(r: &Record) -> RecordState {
    RecordState {
        record: r.record & FileReference::RECORD_MASK,
        sequence: r.sequence,
        folder: r.folder,
        meta: Meta {
            size: r.size,
            date_modified: r.modified,
            date_created: r.created,
            date_accessed: r.accessed,
            attributes: r.attributes,
        },
        names: r
            .names
            .iter()
            .filter_map(|n| {
                Some(LinkName {
                    parent: FileReference::from_u64(n.parent),
                    name: NameBuf::from_wtf8(&n.name).ok()?,
                })
            })
            .collect(),
    }
}

/// A change as sent on the pipe.
pub fn change_to_wire(c: &RecordChange) -> Change {
    match c {
        RecordChange::Upsert(s) => Change::Upsert(to_wire(s)),
        RecordChange::Remove(f) => Change::Remove(f.to_u64()),
    }
}

/// A wire change as a record change.
pub fn change_from_wire(c: &Change) -> RecordChange {
    match c {
        Change::Upsert(r) => RecordChange::Upsert(from_wire(r)),
        Change::Remove(f) => RecordChange::Remove(FileReference::from_u64(*f)),
    }
}
