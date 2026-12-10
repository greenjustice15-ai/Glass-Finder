use super::*;
use crate::index::store::{Kind, Meta, Name, UNKNOWN_U64};
use crate::query::{CancelToken, Query, SearchOptions};
use crate::results::SortedResults;

fn meta(size: u64, date: u64) -> Meta {
    Meta {
        size,
        date_modified: date,
        ..Meta::UNKNOWN
    }
}

/// C:\b\Zeta.txt, C:\b\alpha.txt, C:\A\beta.txt, C:\A\x\Gamma.txt, D:\delta
fn store() -> Store {
    let mut s = Store::default();
    let n = |t| Name::new(t).unwrap();
    let c = s.insert_root(n("C:"), &Meta::UNKNOWN).unwrap();
    let d = s.insert_root(n("D:"), &Meta::UNKNOWN).unwrap();
    let b = s.insert(c, n("b"), Kind::Folder, &meta(0, 5)).unwrap();
    let a = s.insert(c, n("A"), Kind::Folder, &meta(0, 6)).unwrap();
    s.insert(b, n("Zeta.txt"), Kind::File, &meta(30, 1))
        .unwrap();
    s.insert(b, n("alpha.txt"), Kind::File, &meta(10, 4))
        .unwrap();
    s.insert(a, n("beta.txt"), Kind::File, &meta(20, 3))
        .unwrap();
    let x = s.insert(a, n("x"), Kind::Folder, &meta(0, 7)).unwrap();
    s.insert(x, n("Gamma.txt"), Kind::File, &meta(UNKNOWN_U64, 2))
        .unwrap();
    s.insert(d, n("delta"), Kind::File, &meta(5, UNKNOWN_U64))
        .unwrap();
    s
}

fn names(store: &Store, ids: &[u32]) -> Vec<String> {
    ids.iter()
        .map(|&id| store.name(EntryId::new(id)).to_string_lossy().into_owned())
        .collect()
}

fn full_paths(store: &Store, ids: &[u32]) -> Vec<String> {
    ids.iter()
        .map(|&id| store.full_path(EntryId::new(id)))
        .collect()
}

fn search(store: &Store, query: &str) -> ResultSet {
    Query::parse(query, &SearchOptions::default())
        .search(store, &CancelToken::never())
        .unwrap()
}

fn sorted(store: &Store, query: &str, column: SortColumn, desc: bool) -> Vec<String> {
    let index = SortIndex::build(store);
    let r = search(store, query);
    let s = SortedResults::new(store, &index, &r, column, desc);
    s.rows(store, 0, usize::MAX)
        .into_iter()
        .map(|r| r.name)
        .collect()
}

#[test]
fn name_order_ignores_case() {
    let s = store();
    assert_eq!(
        sorted(&s, ".txt", SortColumn::Name, false),
        ["alpha.txt", "beta.txt", "Gamma.txt", "Zeta.txt"]
    );
    assert_eq!(
        sorted(&s, ".txt", SortColumn::Name, true),
        ["Zeta.txt", "Gamma.txt", "beta.txt", "alpha.txt"]
    );
}

#[test]
fn path_order_compares_folder_by_folder() {
    let s = store();
    let index = SortIndex::build(&s);
    assert_eq!(
        full_paths(&s, &index.all(&s, SortColumn::Path)),
        [
            "C:",
            "D:",
            "C:\\A",
            "C:\\b",
            "C:\\A\\beta.txt",
            "C:\\A\\x",
            "C:\\A\\x\\Gamma.txt",
            "C:\\b\\alpha.txt",
            "C:\\b\\Zeta.txt",
            "D:\\delta",
        ]
    );
}

#[test]
fn equal_names_sort_by_folder_path() {
    let mut s = Store::default();
    let n = |t| Name::new(t).unwrap();
    let c = s.insert_root(n("C:"), &Meta::UNKNOWN).unwrap();
    let z = s.insert(c, n("z"), Kind::Folder, &Meta::UNKNOWN).unwrap();
    let a = s.insert(c, n("a"), Kind::Folder, &Meta::UNKNOWN).unwrap();
    let az = s.insert(a, n("z"), Kind::Folder, &Meta::UNKNOWN).unwrap();
    // Inserted in the opposite order of their folder paths.
    s.insert(z, n("same"), Kind::File, &meta(1, 1)).unwrap();
    s.insert(az, n("same"), Kind::File, &meta(1, 1)).unwrap();
    s.insert(a, n("same"), Kind::File, &meta(1, 1)).unwrap();
    s.insert(c, n("same"), Kind::File, &meta(1, 1)).unwrap();
    let index = SortIndex::build(&s);
    let r = search(&s, "same");
    let want = ["C:\\same", "C:\\a\\same", "C:\\a\\z\\same", "C:\\z\\same"];
    for column in [SortColumn::Name, SortColumn::Size, SortColumn::DateModified] {
        assert_eq!(full_paths(&s, &index.sort(&s, &r, column)), want);
    }
    assert_eq!(full_paths(&s, &index.sort(&s, &r, SortColumn::Path)), want);
}

#[test]
fn sparse_and_dense_sorts_agree() {
    let s = store();
    let index = SortIndex::build(&s);
    let r = search(&s, "a");
    for column in SortColumn::ALL {
        let dense = filter(index.base.order(column), Some(r.words()), [&[], &[]]);
        assert_eq!(index.sort(&s, &r, column), dense, "{column:?}");
    }
}

#[test]
fn size_and_date_sort_with_unknown_last_and_name_ties() {
    let s = store();
    assert_eq!(
        sorted(&s, ".txt", SortColumn::Size, false),
        ["alpha.txt", "beta.txt", "Zeta.txt", "Gamma.txt"]
    );
    assert_eq!(
        sorted(&s, "file:", SortColumn::DateModified, false),
        ["Zeta.txt", "Gamma.txt", "beta.txt", "alpha.txt", "delta"]
    );
    // Folders by folder size: x = 0 (Gamma's size is unknown), D: = 5,
    // A = 20, b = 40, C: = 60.
    assert_eq!(
        sorted(&s, "folder:", SortColumn::Size, false),
        ["x", "D:", "A", "b", "C:"]
    );
}

#[test]
fn non_ascii_names_fold_case() {
    assert_eq!(
        cmp_names("Äb".as_bytes(), "äa".as_bytes()),
        Ordering::Greater
    );
    assert_eq!(cmp_names(b"ABC", b"abc"), Ordering::Less);
    assert_eq!(cmp_names(b"a", b"B"), Ordering::Less);
}

#[test]
fn orders_agree_with_the_comparison() {
    let s = random_store(5_000, &mut Rng(7));
    let index = SortIndex::build(&s);
    for column in SortColumn::ALL {
        let all = index.all(&s, column);
        assert_eq!(all.len(), s.live_count());
        for w in all.windows(2) {
            assert_eq!(
                cmp_entries(&s, column, w[0], w[1]),
                Ordering::Less,
                "{column:?}: {} before {}",
                s.full_path(EntryId::new(w[0])),
                s.full_path(EntryId::new(w[1]))
            );
        }
    }
}

/// A random tree of about `n` entries on two drives, with many equal names
/// (in one folder and across folders), equal sizes and equal dates.
fn random_store(n: usize, rng: &mut Rng) -> Store {
    let mut s = Store::default();
    let mut folders = vec![
        s.insert_root(Name::new("C:").unwrap(), &Meta::UNKNOWN)
            .unwrap(),
        s.insert_root(Name::new("D:").unwrap(), &Meta::UNKNOWN)
            .unwrap(),
    ];
    let shared = [
        "dup.txt",
        "Report.pdf",
        "report.pdf",
        "REPORT.PDF",
        "émile.doc",
        "Émile.doc",
        "a",
        "A",
        "src",
        "Src",
        "main",
    ];
    for i in 0..n {
        let parent = folders[rng.below(folders.len())];
        let own = format!("f{}.txt", rng.below(n));
        let name = if rng.below(3) == 0 {
            shared[rng.below(shared.len())]
        } else {
            own.as_str()
        };
        let name = Name::new(name).unwrap();
        if i % 6 == 0 {
            folders.push(
                s.insert(parent, name, Kind::Folder, &Meta::UNKNOWN)
                    .unwrap(),
            );
        } else {
            let size = if rng.below(10) == 0 {
                UNKNOWN_U64
            } else {
                rng.next() % 64
            };
            s.insert(parent, name, Kind::File, &meta(size, rng.next() % 16))
                .unwrap();
        }
    }
    s
}

/// xorshift64*: a small deterministic generator for the mutation test.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

/// Random inserts, deletes, file renames and moves, sizes and dates.
fn mutate(s: &mut Store, rng: &mut Rng, steps: usize) {
    let names = ["dup.txt", "Report.pdf", "a", "Zz", "émile.doc", "rep", "x1"];
    for _ in 0..steps {
        let live: Vec<EntryId> = s.iter().collect();
        let folders: Vec<EntryId> = live.iter().copied().filter(|&e| s.is_folder(e)).collect();
        let files: Vec<EntryId> = live.iter().copied().filter(|&e| !s.is_folder(e)).collect();
        let folder = folders[rng.below(folders.len())];
        let file = files[rng.below(files.len())];
        let name = Name::new(names[rng.below(names.len())]).unwrap();
        match rng.below(8) {
            0 => {
                s.insert(
                    folder,
                    name,
                    Kind::File,
                    &meta(rng.next() % 1000, rng.next() % 50),
                )
                .unwrap();
            }
            1 => {
                s.insert(folder, name, Kind::Folder, &Meta::UNKNOWN)
                    .unwrap();
            }
            2 => s.delete(file).unwrap(),
            3 => s.rename(file, name).unwrap(),
            4 => s.move_entry(file, folder).unwrap(),
            5 | 6 => s.set_size(file, rng.next() % 1000).unwrap(),
            _ => s.set_date_modified(file, rng.next() % 50).unwrap(),
        }
    }
}

/// Compares every sort; says which of dense and sparse result sets it saw.
fn assert_same_sorts(s: &Store, got: &SortIndex, want: &SortIndex) -> [bool; 2] {
    let mut sizes = [false; 2];
    for column in SortColumn::ALL {
        assert_eq!(got.all(s, column), want.all(s, column), "all, {column:?}");
        // Sparse (under 1/32 of the entries: "x1 | zz", "émile") and dense
        // (".txt", "a") result sets.
        for q in ["rep", "dup", ".txt", "a", "x1 | zz", "émile", "f1"] {
            let r = search(s, q);
            sizes[usize::from(r.len() < s.len() / SPARSE)] = true;
            assert_eq!(
                got.sort(s, &r, column),
                want.sort(s, &r, column),
                "{q}, {column:?}"
            );
        }
    }
    sizes
}

#[test]
fn a_delta_sorts_like_a_fresh_build() {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let mut s = random_store(8_000, &mut rng);
    let base = SortIndex::build(&s);
    s.track_changes();
    let mut current = base.clone();
    for round in 0..6 {
        mutate(&mut s, &mut rng, 60);
        let updated = current.updated(&s).expect("a delta");
        assert!(updated.is_current(&s));
        assert!(updated.delta_len() > 0, "round {round}");
        let fresh = SortIndex::build(&s);
        let seen = assert_same_sorts(&s, &updated, &fresh);
        assert_eq!(seen, [true, true], "dense and sparse result sets");
        let rebased = updated.rebased(&s);
        assert_eq!(rebased.delta_len(), 0);
        assert_same_sorts(&s, &rebased, &fresh);
        if round == 3 {
            // Start the next delta from the rebased data, as the app does.
            s.track_changes();
            current = rebased;
        } else {
            current = updated;
        }
    }
}

#[test]
fn metadata_only_changes_keep_the_orders_of_untouched_entries() {
    let mut s = store();
    let base = SortIndex::build(&s);
    s.track_changes();
    let unchanged = base.updated(&s).unwrap();
    assert_eq!(unchanged.delta_len(), 0);
    let gamma = s
        .iter()
        .find(|&e| s.name(e).to_string_lossy() == "Gamma.txt")
        .unwrap();
    s.set_size(gamma, 1).unwrap();
    let updated = base.updated(&s).unwrap();
    // Gamma and the folders above it (x, A, C:) changed.
    assert_eq!(updated.delta_len(), 4);
    // A new size moves them in the size and date orders only.
    let delta = updated.delta.as_ref().unwrap();
    assert!(delta.sorted(SortColumn::Name).is_empty());
    assert!(delta.sorted(SortColumn::Path).is_empty());
    assert_eq!(delta.sorted(SortColumn::Size).len(), 4);
    assert_eq!(
        names(&s, &updated.all(&s, SortColumn::Size))[..4],
        // Equal sizes: the name order, folders first.
        ["x", "Gamma.txt", "D:", "delta"]
    );
    assert_same_sorts(&s, &updated, &SortIndex::build(&s));
}

#[test]
fn restructured_stores_and_other_baselines_need_a_build() {
    let mut s = store();
    let base = SortIndex::build(&s);
    assert!(base.updated(&s).is_none(), "no change log");
    s.track_changes();
    let a = s.iter().find(|&e| s.name(e).as_bytes() == b"A").unwrap();
    s.rename(a, Name::new("renamed").unwrap()).unwrap();
    assert!(s.changes().unwrap().restructured());
    assert!(base.updated(&s).is_none());

    let mut s = store();
    let base = SortIndex::build(&s);
    s.track_changes();
    let b = s.iter().find(|&e| s.name(e).as_bytes() == b"b").unwrap();
    let new = s.insert(b, Name::new("new").unwrap(), Kind::Folder, &Meta::UNKNOWN);
    // A folder made after the baseline may be renamed: it is in the delta.
    s.rename(new.unwrap(), Name::new("newer").unwrap()).unwrap();
    assert!(!s.changes().unwrap().restructured());
    assert!(base.updated(&s).is_some());
    s.compact();
    assert!(base.updated(&s).is_none(), "compacted");

    let s2 = store();
    let mut s3 = store();
    s3.track_changes();
    assert!(
        SortIndex::build(&s2).updated(&s3).is_none(),
        "other baseline"
    );
}
