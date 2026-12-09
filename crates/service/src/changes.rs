//! From USN journal records to index changes.
//!
//! The journal says which files changed and why, not what they look like
//! now, so the service reads every changed record again and sends its
//! current state. Records changed several times in one read are read once,
//! in the order they first appear (a new folder comes before the files
//! created in it).

use gf_engine::source::ntfs::FileReference;
use gf_engine::source::ntfs::entries::{RecordChange, RecordState, is_system_record};
use gf_engine::source::ntfs::usn::UsnChange;
use gf_engine::source::ntfs::volume::ScanError;
use std::collections::HashMap;

/// What [`changes_from_usn`] made of a journal read.
#[derive(Debug, Default)]
pub struct Translated {
    /// The changes, in journal order.
    pub changes: Vec<RecordChange>,
    /// Records that could not be read again (their changes are lost until
    /// the next scan).
    pub unreadable: u64,
}

/// The changes the index must follow for `records`, reading each changed
/// record's current state through `state`.
pub fn changes_from_usn<'a>(
    records: impl IntoIterator<Item = &'a UsnChange>,
    state: &mut dyn FnMut(u64) -> Result<Option<RecordState>, ScanError>,
) -> Translated {
    // Record number to the file references the journal named for it (more
    // than one when the record was deleted and reused).
    let mut seen: HashMap<u64, Vec<FileReference>> = HashMap::new();
    let mut order: Vec<u64> = Vec::new();
    for r in records {
        if !r.reason.affects_index() {
            continue;
        }
        let Some(f) = r.file.ntfs() else { continue };
        if is_system_record(f.record) {
            continue;
        }
        let refs = seen.entry(f.record).or_insert_with(|| {
            order.push(f.record);
            Vec::new()
        });
        if !refs.contains(&f) {
            refs.push(f);
        }
    }
    let mut out = Translated::default();
    for record in order {
        let refs = &seen[&record];
        match state(record) {
            Ok(now) => {
                let sequence = now.as_ref().map(|s| s.sequence);
                out.changes.extend(
                    refs.iter()
                        .filter(|f| Some(f.sequence) != sequence)
                        .map(|&f| RecordChange::Remove(f)),
                );
                if let Some(s) = now {
                    out.changes.push(RecordChange::Upsert(s));
                }
            }
            Err(_) => out.unreadable += 1,
        }
    }
    out
}
