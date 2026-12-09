use super::*;
use crate::index::store::{EntryId, Kind, Meta, Name};
use std::path::PathBuf;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let p = std::env::temp_dir().join(format!("gf-snapshot-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        Self(p)
    }

    fn file(&self) -> PathBuf {
        self.0.join("inst").join(FILE_NAME)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn n(s: &str) -> Name<'_> {
    Name::new(s).unwrap()
}

fn meta(i: u64) -> Meta {
    Meta {
        size: i * 10,
        date_modified: 130_000_000_000_000_000 + i,
        date_created: 120_000_000_000_000_000 + i,
        date_accessed: 125_000_000_000_000_000 + i,
        attributes: 0x20,
    }
}

/// A store with every column, a rename (name out of order, dead bytes), a
/// delete (tombstone), a move under a newer folder (parent order broken), two
/// roots and a long non-ASCII name.
fn sample(config: ColumnConfig) -> Store {
    let mut s = Store::new(config);
    let c = s.insert_root(n("C:"), &Meta::UNKNOWN).unwrap();
    let d = s.insert_root(n("D:"), &Meta::UNKNOWN).unwrap();
    let mut folders = vec![c, d];
    for i in 0..300u64 {
        let parent = folders[(i as usize * 7) % folders.len()];
        let kind = if i % 5 == 0 { Kind::Folder } else { Kind::File };
        let name = format!("entry-{i}-{}", "é".repeat((i % 3) as usize * 50));
        let id = s.insert(parent, n(&name), kind, &meta(i)).unwrap();
        if kind == Kind::Folder {
            folders.push(id);
        }
    }
    s.rename(EntryId::new(10), n("renamed.txt")).unwrap();
    s.delete(EntryId::new(11)).unwrap();
    let newest = s
        .insert(c, n("newest"), Kind::Folder, &Meta::UNKNOWN)
        .unwrap();
    s.move_entry(folders[3], newest).unwrap();
    s
}

fn volumes() -> Vec<VolumeRecord> {
    vec![
        VolumeRecord {
            name: "C:".into(),
            path: "C:\\".into(),
            file_system: "NTFS".into(),
            serial: 0xDEAD_BEEF,
            usn_journal_id: 7,
            checkpoint_usn: -3,
            mft_records: 99,
            last_scan: 133_000_000_000_000_000,
        },
        VolumeRecord {
            name: "D:".into(),
            path: "D:\\".into(),
            ..VolumeRecord::default()
        },
    ]
}

fn assert_same(a: &Store, b: &Store) {
    assert_eq!(a.config(), b.config());
    assert_eq!(a.len(), b.len());
    assert_eq!(a.live_count(), b.live_count());
    assert_eq!(a.name_offsets(), b.name_offsets());
    assert_eq!(a.name_pool(), b.name_pool());
    assert_eq!(a.parents(), b.parents());
    assert_eq!(a.flags_column(), b.flags_column());
    assert_eq!(a.size_column(), b.size_column());
    assert_eq!(a.date_modified_column(), b.date_modified_column());
    assert_eq!(a.date_created_column(), b.date_created_column());
    assert_eq!(a.date_accessed_column(), b.date_accessed_column());
    assert_eq!(a.attributes_column(), b.attributes_column());
    assert_eq!(a.ordered_name_end(), b.ordered_name_end());
    assert_eq!(a.names_out_of_order(), b.names_out_of_order());
    assert_eq!(a.dead_name_bytes(), b.dead_name_bytes());
    assert_eq!(a.parent_order_intact(), b.parent_order_intact());
    assert_eq!(a.roots().collect::<Vec<_>>(), b.roots().collect::<Vec<_>>());
    for id in a.iter() {
        assert_eq!(a.full_path(id), b.full_path(id));
    }
}

#[test]
fn round_trip_keeps_every_column_and_the_sort_data() {
    let dir = TempDir::new("round-trip");
    let store = sample(ColumnConfig::ALL);
    assert!(!store.name_order_intact() && !store.parent_order_intact());
    let sort = SortIndex::build(&store);
    let bytes = save(&dir.file(), &store, Some(&sort), &volumes()).unwrap();
    assert_eq!(bytes, fs::metadata(dir.file()).unwrap().len());

    let snap = load(&dir.file()).unwrap();
    assert_same(&store, &snap.store);
    assert_ne!(snap.store.generation(), store.generation());
    let loaded = snap.sort.expect("sort data saved");
    assert!(loaded.is_current(&snap.store));
    assert_eq!(loaded.parts(), sort.parts());
    assert_eq!(snap.volumes, volumes());
    assert!(snap.writer.starts_with("gf-engine "));
    assert!(snap.saved > 133_000_000_000_000_000);
    assert_eq!(snap.file_bytes, bytes);
}

#[test]
fn default_columns_and_empty_store_round_trip() {
    let dir = TempDir::new("defaults");
    for store in [
        sample(ColumnConfig::DEFAULT),
        Store::new(ColumnConfig::NONE),
    ] {
        save(&dir.file(), &store, None, &[]).unwrap();
        let snap = load(&dir.file()).unwrap();
        assert_same(&store, &snap.store);
        assert!(snap.sort.is_none());
        assert!(snap.volumes.is_empty());
    }
}

#[test]
fn sort_data_with_a_delta_is_saved_merged() {
    let dir = TempDir::new("delta-sort");
    let mut store = sample(ColumnConfig::DEFAULT);
    let sort = SortIndex::build(&store);
    store.track_changes();
    store.delete(EntryId::new(20)).unwrap();
    let file = store.iter().find(|&e| !store.is_folder(e)).unwrap();
    store.set_size(file, 12_345).unwrap();
    let updated = sort.updated(&store).unwrap();
    assert!(updated.delta_len() > 0);
    save(&dir.file(), &store, Some(&updated), &[]).unwrap();
    let snap = load(&dir.file()).unwrap();
    let loaded = snap.sort.expect("sort data saved");
    assert_eq!(loaded.parts(), SortIndex::build(&store).parts());
}

#[test]
fn sort_data_of_another_store_is_not_saved() {
    let dir = TempDir::new("stale-sort");
    let mut store = sample(ColumnConfig::DEFAULT);
    let sort = SortIndex::build(&store);
    store.delete(EntryId::new(20)).unwrap();
    save(&dir.file(), &store, Some(&sort), &[]).unwrap();
    assert!(load(&dir.file()).unwrap().sort.is_none());
}

#[test]
fn damage_is_detected() {
    let dir = TempDir::new("damage");
    let store = sample(ColumnConfig::DEFAULT);
    save(
        &dir.file(),
        &store,
        Some(&SortIndex::build(&store)),
        &volumes(),
    )
    .unwrap();
    let good = fs::read(dir.file()).unwrap();
    let header_len = u32::from_le_bytes(good[16..20].try_into().unwrap()) as usize;
    let damaged = |f: &dyn Fn(&mut Vec<u8>)| {
        let mut b = good.clone();
        f(&mut b);
        fs::write(dir.file(), &b).unwrap();
        load(&dir.file()).unwrap_err()
    };

    assert!(matches!(
        damaged(&|b| b[0] = b'X'),
        SnapshotError::NotASnapshot
    ));
    assert!(matches!(damaged(&|b| b[8] = 9), SnapshotError::Version(9)));
    assert!(matches!(
        damaged(&|b| b[100] ^= 1),
        SnapshotError::Checksum("the header")
    ));
    assert!(matches!(
        damaged(&|b| b[header_len + 5] ^= 0x40),
        SnapshotError::Checksum(_)
    ));
    let last = good.len() - 1;
    assert!(matches!(
        damaged(&|b| b[last] ^= 1),
        SnapshotError::Checksum("sort data")
    ));
    assert!(matches!(
        damaged(&|b| b.truncate(good.len() - 10)),
        SnapshotError::Corrupt(_)
    ));
    assert!(matches!(
        damaged(&|b| b.truncate(50)),
        SnapshotError::NotASnapshot
    ));
    assert!(matches!(
        load(&dir.0.join("missing.gfdb")).unwrap_err(),
        SnapshotError::Io(e) if e.kind() == io::ErrorKind::NotFound
    ));
}

#[test]
fn save_keeps_the_previous_file_as_backup() {
    let dir = TempDir::new("backup");
    let path = dir.file();
    assert_eq!(backup_path(&path).file_name().unwrap(), "Index.backup.gfdb");
    let first = sample(ColumnConfig::DEFAULT);
    let mut second = first.clone();
    second.delete(EntryId::new(30)).unwrap();
    save(&path, &first, None, &[]).unwrap();
    assert!(!backup_path(&path).exists());
    save(&path, &second, None, &[]).unwrap();
    assert!(!temp_path(&path).exists());

    let (snap, from_backup) = load_or_backup(&path).unwrap();
    assert!(!from_backup);
    assert_same(&second, &snap.store);

    fs::write(&path, b"garbage").unwrap();
    let (snap, from_backup) = load_or_backup(&path).unwrap();
    assert!(from_backup);
    assert_same(&first, &snap.store);

    fs::remove_file(backup_path(&path)).unwrap();
    assert!(matches!(
        load_or_backup(&path).unwrap_err(),
        SnapshotError::NotASnapshot
    ));
}

#[test]
fn parts_that_do_not_fit_are_rejected() {
    let store = sample(ColumnConfig::DEFAULT);
    let parts = || StoreParts {
        config: store.config(),
        name_offsets: store.name_offsets().to_vec(),
        name_pool: store.name_pool().to_vec(),
        parents: store.parents().to_vec(),
        flags: store.flags_column().to_vec(),
        size: store.size_column().map(<[u64]>::to_vec),
        date_modified: store.date_modified_column().map(<[u64]>::to_vec),
        ordered_name_end: store.ordered_name_end(),
        names_out_of_order: store.names_out_of_order().to_vec(),
        dead_name_bytes: store.dead_name_bytes(),
        ..StoreParts::default()
    };
    assert!(Store::from_parts(parts()).is_ok());
    let broken: [&dyn Fn(&mut StoreParts); 8] = [
        &|p| {
            p.parents.pop();
        },
        &|p| p.parents[5] = 1_000_000,
        &|p| p.name_offsets[3] = u32::MAX,
        &|p| p.size = None,
        &|p| p.names_out_of_order = vec![5, 4],
        &|p| p.parents[0] = 1,
        &|p| p.mft_record = Some(vec![0; 3]),
        &|p| p.mft_sequence = Some(vec![0; 3]),
    ];
    for f in broken {
        let mut p = parts();
        f(&mut p);
        assert!(Store::from_parts(p).is_err());
    }
    let ids: Vec<u32> = store.iter().map(EntryId::as_u32).collect();
    let sort_parts = |rank_len: usize, size: bool| SortParts {
        name_order: ids.clone(),
        name_rank: vec![0; rank_len],
        path_order: ids.clone(),
        size_order: size.then(|| ids.clone()),
        date_order: Some(ids.clone()),
    };
    assert!(SortIndex::from_parts(&store, sort_parts(store.len(), true)).is_some());
    assert!(SortIndex::from_parts(&store, sort_parts(store.len() - 1, true)).is_none());
    // The store has a size column, so its order must be there.
    assert!(SortIndex::from_parts(&store, sort_parts(store.len(), false)).is_none());
}
