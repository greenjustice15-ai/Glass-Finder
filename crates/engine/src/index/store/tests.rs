use super::*;
use crate::index::tree;

fn n(s: &str) -> Name<'_> {
    Name::new(s).unwrap()
}

fn file(size: u64) -> Meta {
    Meta {
        size,
        date_modified: 1000,
        ..Meta::UNKNOWN
    }
}

/// C:\Users\Desktop\a.txt (10 bytes) and C:\Users\b.bin (5 bytes).
fn sample() -> (Store, [EntryId; 5]) {
    let mut s = Store::new(ColumnConfig::DEFAULT);
    let c = s.insert_root(n("C:"), &Meta::UNKNOWN).unwrap();
    let users = s
        .insert(c, n("Users"), Kind::Folder, &Meta::UNKNOWN)
        .unwrap();
    let desk = s
        .insert(users, n("Desktop"), Kind::Folder, &Meta::UNKNOWN)
        .unwrap();
    let a = s.insert(desk, n("a.txt"), Kind::File, &file(10)).unwrap();
    let b = s.insert(users, n("b.bin"), Kind::File, &file(5)).unwrap();
    (s, [c, users, desk, a, b])
}

fn sorted_children(s: &Store, id: EntryId) -> Vec<EntryId> {
    let mut v: Vec<_> = s.children(id).unwrap().collect();
    v.sort();
    v
}

#[test]
fn store_is_send_and_sync() {
    fn check<T: Send + Sync>() {}
    check::<Store>();
}

#[test]
fn paths_depth_and_names() {
    let (s, [c, users, desk, a, b]) = sample();
    assert_eq!(s.full_path(c), "C:");
    assert_eq!(s.full_path(users), "C:\\Users");
    assert_eq!(s.full_path(a), "C:\\Users\\Desktop\\a.txt");
    let mut path = Vec::new();
    s.path_into(desk, &mut path);
    assert_eq!(path, b"C:\\Users");
    path.clear();
    s.path_into(c, &mut path);
    assert!(path.is_empty());
    assert_eq!(s.name(desk).as_str(), Some("Desktop"));
    assert_eq!([s.depth(c), s.depth(users), s.depth(a)], [0, 1, 3]);
    assert_eq!(s.parent(c), None);
    assert_eq!(s.parent(b), Some(users));
    assert!(s.is_root(c) && s.is_folder(c) && !s.is_folder(a));
    assert_eq!(s.live_count(), 5);
    assert_eq!(s.roots().collect::<Vec<_>>(), vec![c]);
    assert!(s.name_order_intact() && s.parent_order_intact());
}

#[test]
fn folder_sizes_follow_every_mutation() {
    let (mut s, [c, users, desk, a, b]) = sample();
    assert_eq!(s.folder_size(c), Some(15));
    assert_eq!(s.folder_size(desk), Some(10));
    assert_eq!(s.folder_size(a), None);
    assert_eq!(s.size(a), Some(10));

    s.set_size(a, 100).unwrap();
    assert_eq!(
        [s.folder_size(desk), s.folder_size(c)],
        [Some(100), Some(105)]
    );
    // Unknown sizes count as 0.
    s.set_size(a, UNKNOWN_U64).unwrap();
    assert_eq!(s.size(a), None);
    assert_eq!([s.folder_size(desk), s.folder_size(c)], [Some(0), Some(5)]);
    s.set_size(a, 7).unwrap();

    s.move_entry(b, desk).unwrap();
    assert_eq!(
        [s.folder_size(desk), s.folder_size(users)],
        [Some(12), Some(12)]
    );
    s.delete(a).unwrap();
    assert_eq!(s.folder_size(c), Some(5));
    assert_eq!(s.set_size(desk, 1), Err(StoreError::IsAFolder(desk)));

    let before = s.clone();
    s.recompute_folder_sizes();
    assert_eq!(s, before);
}

#[test]
fn rename_tracks_name_order() {
    let (mut s, [_, users, _, a, b]) = sample();
    // The last id's name may move to the end and stay in order.
    s.rename(b, n("bee.bin")).unwrap();
    assert!(s.names_out_of_order().is_empty());
    assert_eq!(s.ordered_name_end(), s.name_pool().len());
    assert_eq!(s.dead_name_bytes(), 6);
    assert!(!s.name_order_intact());

    s.rename(users, n("Benutzer")).unwrap();
    s.rename(a, n("ä.txt")).unwrap();
    assert_eq!(s.names_out_of_order(), &[users.as_u32(), a.as_u32()]);
    assert!(s.name_offsets()[users.index()] as usize >= s.ordered_name_end());
    assert_eq!(s.full_path(a), "C:\\Benutzer\\Desktop\\ä.txt");
    // An insert after that is listed too.
    let c2 = s.insert(users, n("new"), Kind::File, &file(1)).unwrap();
    assert_eq!(s.names_out_of_order().last(), Some(&c2.as_u32()));

    // In-order names sit in id order below the ordered end.
    let ordered: Vec<u32> = (0..s.len() as u32)
        .filter(|i| s.names_out_of_order().binary_search(i).is_err())
        .collect();
    assert!(
        ordered
            .windows(2)
            .all(|w| s.name_offsets()[w[0] as usize] < s.name_offsets()[w[1] as usize])
    );
    assert!(
        ordered
            .iter()
            .all(|&i| (s.name_offsets()[i as usize] as usize) < s.ordered_name_end())
    );

    let map = s.compact();
    assert!(s.name_order_intact());
    assert_eq!(s.ordered_name_end(), s.name_pool().len());
    assert_eq!(
        s.full_path(map.get(a).unwrap()),
        "C:\\Benutzer\\Desktop\\ä.txt"
    );
}

#[test]
fn move_checks_and_parent_order() {
    let (mut s, [c, users, desk, a, b]) = sample();
    assert_eq!(
        s.move_entry(users, desk),
        Err(StoreError::WouldCreateCycle {
            entry: users,
            new_parent: desk
        })
    );
    assert_eq!(
        s.move_entry(users, users),
        Err(StoreError::WouldCreateCycle {
            entry: users,
            new_parent: users
        })
    );
    assert_eq!(s.move_entry(c, users), Err(StoreError::IsARoot(c)));
    assert_eq!(s.move_entry(a, b), Err(StoreError::NotAFolder(b)));
    // A folder moved under a newer folder breaks the parent order.
    let newer = s
        .insert(c, n("Newer"), Kind::Folder, &Meta::UNKNOWN)
        .unwrap();
    s.move_entry(desk, newer).unwrap();
    assert!(!s.parent_order_intact());
    assert_eq!(s.full_path(a), "C:\\Newer\\Desktop\\a.txt");
    assert_eq!(s.depth(a), 3);
    assert_eq!(s.folder_size(newer), Some(10));
    s.ensure_children();
    assert_eq!(sorted_children(&s, newer), vec![desk]);
    assert_eq!(sorted_children(&s, users), vec![b]);
    s.move_entry(desk, users).unwrap();
    assert!(s.parent_order_intact());
    assert_eq!(sorted_children(&s, users), vec![desk, b]);
    assert!(sorted_children(&s, newer).is_empty());
    // Deleting the entry that broke the order restores the flag.
    s.move_entry(desk, newer).unwrap();
    s.delete_subtree(desk).unwrap();
    assert!(s.parent_order_intact());
}

#[test]
fn delete_and_tombstones() {
    let (mut s, [c, users, desk, a, b]) = sample();
    assert_eq!(s.delete(desk), Err(StoreError::HasLiveChildren(desk)));
    s.delete(a).unwrap();
    assert_eq!(s.delete(a), Err(StoreError::Deleted(a)));
    s.delete(desk).unwrap();
    assert_eq!(
        s.iter().collect::<Vec<_>>(),
        vec![c, users, b],
        "iterators skip tombstones"
    );
    assert_eq!(s.tombstone_count(), 2);
    assert_eq!(
        s.child_counts(users),
        Some(tree::ChildCounts {
            files: 1,
            folders: 0
        })
    );
    assert_eq!(
        s.insert(desk, n("x"), Kind::File, &file(1)),
        Err(StoreError::Deleted(desk))
    );
    assert_eq!(
        s.rename(EntryId::new(99), n("x")),
        Err(StoreError::NoSuchEntry(EntryId::new(99)))
    );
    assert_eq!(s.delete_subtree(c).unwrap(), 3);
    assert_eq!(s.live_count(), 0);
    assert_eq!(s.roots().count(), 0);
    assert_eq!(s.iter().count(), 0);
    let map = s.compact();
    assert!(s.is_empty());
    assert_eq!(map.get(c), None);
}

#[test]
fn child_counts_and_children_index_patching() {
    let (mut s, [c, users, desk, a, b]) = sample();
    assert!(s.children_ready(), "a new store starts with an empty index");
    assert_eq!(
        s.child_counts(users),
        Some(tree::ChildCounts {
            files: 1,
            folders: 1
        })
    );
    assert_eq!(sorted_children(&s, desk), vec![a]);
    assert_eq!(sorted_children(&s, c), vec![users]);
    // Many inserts overflow the patch list: the index is dropped, then rebuilt.
    for i in 0..5000 {
        s.insert(desk, n(&format!("f{i}")), Kind::File, &file(1))
            .unwrap();
    }
    assert!(!s.children_ready());
    assert_eq!(s.children(desk).map(Iterator::count), None);
    s.ensure_children();
    assert_eq!(s.child_counts(desk).unwrap().files, 5001);
    assert_eq!(s.folder_size(desk), Some(5010));
    assert_eq!(s.folder_size(c), Some(5015));
    let _ = b;
}

#[test]
fn compact_restores_orders_and_maps_ids() {
    let (mut s, [c, users, desk, a, b]) = sample();
    let newer = s
        .insert(c, n("Newer"), Kind::Folder, &Meta::UNKNOWN)
        .unwrap();
    s.move_entry(users, newer).unwrap();
    s.rename(desk, n("Schreibtisch")).unwrap();
    s.delete(b).unwrap();
    let paths: Vec<String> = s.iter().map(|e| s.full_path(e)).collect();
    let map = s.compact();
    assert!(s.name_order_intact() && s.parent_order_intact());
    assert_eq!(s.tombstone_count(), 0);
    assert_eq!(map.get(b), None);
    let mut after: Vec<String> = s.iter().map(|e| s.full_path(e)).collect();
    let mut before = paths;
    before.sort();
    after.sort();
    assert_eq!(before, after);
    assert_eq!(
        s.full_path(map.get(a).unwrap()),
        "C:\\Newer\\Users\\Schreibtisch\\a.txt"
    );
    assert_eq!(s.folder_size(map.get(newer).unwrap()), Some(10));
    // Parent-first: every parent id is smaller than its children's ids.
    assert!(s.iter().all(|e| s.parent(e).is_none_or(|p| p < e)));
}

#[test]
fn disabled_columns_allocate_nothing() {
    let mut s = Store::new(ColumnConfig::NONE);
    let c = s.insert_root(n("C:"), &Meta::UNKNOWN).unwrap();
    let f = s.insert(c, n("f"), Kind::File, &file(10)).unwrap();
    assert_eq!(s.size(f), None);
    assert_eq!(s.folder_size(c), None);
    s.set_size(f, 3).unwrap();
    s.set_date_modified(f, 3).unwrap();
    assert_eq!(s.meta(f), Meta::UNKNOWN);
    let mem = s.heap_bytes();
    assert_eq!(mem.size + mem.date_modified + mem.attributes, 0);

    let mut all = Store::new(ColumnConfig::ALL);
    let c = all.insert_root(n("C:"), &Meta::UNKNOWN).unwrap();
    let f = all.insert(c, n("f"), Kind::File, &file(10)).unwrap();
    all.set_date_created(f, 5).unwrap();
    all.set_date_accessed(f, 6).unwrap();
    all.set_attributes(f, 0x20).unwrap();
    assert_eq!(
        [all.date_created(f), all.date_accessed(f)],
        [Some(5), Some(6)]
    );
    assert_eq!(all.attributes(f), Some(0x20));
    assert!(all.heap_bytes().attributes > 0);
}

#[test]
fn long_and_unicode_names_in_the_pool() {
    let mut s = Store::default();
    let c = s.insert_root(n("C:"), &Meta::UNKNOWN).unwrap();
    let long = "é".repeat(255); // 510 bytes: two-byte varint
    let f = s.insert(c, n(&long), Kind::File, &file(1)).unwrap();
    let lone = NameBuf::from_utf16(&[0x61, 0xDC00]).unwrap();
    let g = s.insert(c, lone.as_name(), Kind::File, &file(1)).unwrap();
    assert_eq!(s.name(f).as_str(), Some(long.as_str()));
    assert_eq!(s.name(g).to_utf16(), vec![0x61, 0xDC00]);
    assert_eq!(s.full_path(g), "C:\\a\u{FFFD}");
    let (h, len) = pool_name_header(s.name_pool(), s.name_offsets()[f.index()] as usize);
    assert_eq!((h, len), (2, 510));
}

#[test]
fn builder_orders_parent_first_and_reports_orphans() {
    let mut b = StoreBuilder::new(ColumnConfig::DEFAULT);
    let add = |b: &mut StoreBuilder, key, parent, name: &str, kind, size| {
        b.add(BuildEntry {
            key,
            parent,
            name: Name::new(name).unwrap(),
            kind,
            meta: file(size),
            reconstructed: false,
        })
        .unwrap();
    };
    // Children before parents, keys out of order.
    add(&mut b, 50, Some(20), "deep.txt", Kind::File, 4);
    add(&mut b, 20, Some(10), "sub", Kind::Folder, 0);
    add(&mut b, 30, Some(1), "top.txt", Kind::File, 1);
    add(&mut b, 10, Some(1), "dir", Kind::Folder, 0);
    add(&mut b, 1, None, "C:", Kind::Folder, 0);
    add(&mut b, 40, Some(10), "x.txt", Kind::File, 2);
    // Orphans: unknown parent, a file as parent, a cycle, and below an orphan.
    add(&mut b, 60, Some(999), "lost.txt", Kind::File, 1);
    add(&mut b, 61, Some(30), "under-file", Kind::File, 1);
    add(&mut b, 70, Some(71), "cyc-a", Kind::Folder, 0);
    add(&mut b, 71, Some(70), "cyc-b", Kind::Folder, 0);
    add(&mut b, 80, Some(81), "lost-dir", Kind::Folder, 0);
    add(&mut b, 82, Some(80), "below-lost", Kind::File, 1);
    // Duplicate key: the last data wins at the first position.
    add(&mut b, 40, Some(10), "x2.txt", Kind::File, 3);
    let (s, report) = b.build();
    assert_eq!(report.entries, 6);
    assert_eq!(report.roots, 1);
    assert_eq!(report.duplicate_keys, 1);
    assert_eq!(report.orphans, vec![60, 61, 80]);
    assert_eq!(report.dropped, 6);
    let paths: Vec<String> = s.iter().map(|e| s.full_path(e)).collect();
    assert_eq!(
        paths,
        [
            "C:",
            "C:\\top.txt",
            "C:\\dir",
            "C:\\dir\\sub",
            "C:\\dir\\x2.txt",
            "C:\\dir\\sub\\deep.txt"
        ]
    );
    assert!(s.name_order_intact() && s.parent_order_intact());
    assert_eq!(s.folder_size(EntryId::new(0)), Some(8));
    assert_eq!(s.folder_size(EntryId::new(2)), Some(7));
}

#[test]
fn builder_marks_reconstructed_folders_only() {
    let mut b = StoreBuilder::new(ColumnConfig::DEFAULT);
    b.add(BuildEntry {
        key: 0,
        parent: None,
        name: n("D:"),
        kind: Kind::File, // roots are always folders
        meta: Meta::UNKNOWN,
        reconstructed: true,
    })
    .unwrap();
    b.add(BuildEntry {
        key: 1,
        parent: Some(0),
        name: n("f"),
        kind: Kind::File,
        meta: file(3),
        reconstructed: true, // ignored for files
    })
    .unwrap();
    assert_eq!(b.added_name(1).as_str(), Some("f"));
    let (mut s, _) = b.build();
    let root = EntryId::new(0);
    assert!(s.is_folder(root) && s.is_root(root) && s.is_reconstructed(root));
    assert!(!s.is_reconstructed(EntryId::new(1)));
    s.clear_reconstructed(root).unwrap();
    assert!(!s.is_reconstructed(root));
}

#[test]
fn heap_bytes_counts_columns() {
    let (mut s, _) = sample();
    s.shrink_to_fit();
    let m = s.heap_bytes();
    assert_eq!(m.name_offsets, 5 * 4);
    assert_eq!(m.parents, 5 * 4);
    assert_eq!(m.flags, 5 * 2);
    assert_eq!(m.size, 5 * 8);
    assert_eq!(m.date_modified, 5 * 8);
    assert_eq!(m.date_created, 0);
    assert_eq!(m.name_pool, s.name_pool().len());
    assert!(m.total() >= m.columns_total());
}
