//! Evaluation tests on a small hand-made tree: each query's results are
//! checked against an expected list and against the naive evaluator.

use super::*;
use crate::index::store::{EntryId, Kind, Meta, Name};

/// Full paths; a trailing `\` marks a folder. Parents come first.
const TREE: &[&str] = &[
    "C:\\",
    "C:\\Windows\\",
    "C:\\Windows\\System32\\",
    "C:\\Windows\\System32\\drivers\\",
    "C:\\Windows\\System32\\drivers\\etc\\",
    "C:\\Windows\\System32\\drivers\\etc\\hosts",
    "C:\\Windows\\System32\\notepad.exe",
    "C:\\Windows\\notepad.exe",
    "C:\\Windows\\Media\\",
    "C:\\Windows\\Media\\chord.wav",
    "C:\\Windows\\Media2\\",
    "C:\\Program Files\\",
    "C:\\Program Files\\App\\",
    "C:\\Program Files\\App\\app.exe",
    "C:\\Users\\",
    "C:\\Users\\Me\\",
    "C:\\Users\\Me\\Downloads\\",
    "C:\\Users\\Me\\Downloads\\song.mp3",
    "C:\\Users\\Me\\Downloads\\Song Remix.MP3",
    "C:\\Users\\Me\\Downloads\\setup.exe",
    "C:\\Users\\Me\\Documents\\",
    "C:\\Users\\Me\\Documents\\Report.pdf",
    "C:\\Users\\Me\\Documents\\report 2023.docx",
    "C:\\Users\\Me\\Documents\\café menu.txt",
    "C:\\Users\\Me\\Documents\\Résumé.pdf",
    "C:\\Users\\Me\\Documents\\my_data.csv",
    "C:\\Users\\Me\\Documents\\database.db",
    "C:\\Users\\Me\\AppData\\",
    "C:\\Users\\Me\\AppData\\Local\\",
    "C:\\Users\\Me\\AppData\\Local\\cache.bin",
    "D:\\",
    "D:\\Music\\",
    "D:\\Music\\a|b.txt",
    "D:\\Music\\track01.mp3",
    "D:\\Music\\!hit.mp3",
    "D:\\Music\\star*.txt",
    "D:\\Backup\\",
    "D:\\Backup\\report.pdf.bak",
];

fn build() -> Store {
    let mut store = Store::default();
    let mut ids: Vec<(String, EntryId)> = Vec::new();
    for &p in TREE {
        let folder = p.ends_with('\\');
        let p = p.trim_end_matches('\\');
        let (parent, name) = match p.rfind('\\') {
            Some(i) => (Some(&p[..i]), &p[i + 1..]),
            None => (None, p),
        };
        let name = Name::new(name).expect("valid name");
        let id = match parent {
            None => store.insert_root(name, &Meta::UNKNOWN),
            Some(par) => {
                let pid = ids.iter().find(|(s, _)| s == par).expect("parent first").1;
                let kind = if folder { Kind::Folder } else { Kind::File };
                store.insert(pid, name, kind, &Meta::UNKNOWN)
            }
        }
        .expect("insert");
        ids.push((p.to_owned(), id));
    }
    store
}

fn paths(store: &Store, ids: &[u32]) -> Vec<String> {
    let mut v: Vec<String> = ids
        .iter()
        .map(|&i| store.full_path(EntryId::new(i)))
        .collect();
    v.sort();
    v
}

/// Runs a query both ways; asserts they agree and returns the sorted paths.
fn run_with(store: &Store, text: &str, o: &SearchOptions) -> Vec<String> {
    let q = Query::parse(text, o);
    let fast = q
        .search(store, &CancelToken::never())
        .expect("not cancelled");
    let naive = naive::evaluate(store, text, o);
    assert_eq!(fast.to_ids(), naive, "optimised vs naive for {text:?}");
    paths(store, &naive)
}

fn run(text: &str) -> Vec<String> {
    run_with(&build(), text, &SearchOptions::default())
}

fn expect(text: &str, want: &[&str]) {
    expect_with(text, &SearchOptions::default(), want);
}

fn expect_with(text: &str, o: &SearchOptions, want: &[&str]) {
    let mut want: Vec<String> = want.iter().map(|s| (*s).to_owned()).collect();
    want.sort();
    assert_eq!(run_with(&build(), text, o), want, "query {text:?}");
}

const DOCS: &str = "C:\\Users\\Me\\Documents\\";

fn doc(name: &str) -> String {
    format!("{DOCS}{name}")
}

#[test]
fn syn_021_empty_search_shows_everything() {
    assert_eq!(run("").len(), TREE.len());
    assert_eq!(run("   ").len(), TREE.len());
}

#[test]
fn syn_002_and() {
    expect(
        "report pdf",
        &[&doc("Report.pdf"), "D:\\Backup\\report.pdf.bak"],
    );
}

#[test]
fn syn_003_or() {
    let want = [
        "C:\\Users\\Me\\Downloads\\song.mp3",
        "C:\\Users\\Me\\Downloads\\Song Remix.MP3",
        "C:\\Users\\Me\\Downloads\\setup.exe",
    ];
    expect("song|setup", &want);
    expect("song | setup", &want);
}

#[test]
fn syn_004_not() {
    expect("report !pdf", &[&doc("report 2023.docx")]);
    expect("report !<pdf|docx>", &[]);
    assert_eq!(run("!report").len(), TREE.len() - 3);
}

#[test]
fn syn_005_groups() {
    expect("<song|setup> exe", &["C:\\Users\\Me\\Downloads\\setup.exe"]);
}

#[test]
fn syn_006_quotes() {
    expect("\"report 2023\"", &[&doc("report 2023.docx")]);
    expect("\"a|b\"", &["D:\\Music\\a|b.txt"]);
    expect("\"!hit\"", &["D:\\Music\\!hit.mp3"]);
}

#[test]
fn syn_007_008_precedence() {
    expect("notepad windows | song", &[]);
    let and_first = SearchOptions {
        precedence: Precedence::AndFirst,
        ..SearchOptions::default()
    };
    expect_with(
        "notepad windows | song",
        &and_first,
        &[
            "C:\\Users\\Me\\Downloads\\song.mp3",
            "C:\\Users\\Me\\Downloads\\Song Remix.MP3",
        ],
    );
}

#[test]
fn syn_010_literal_operators() {
    expect("song OR setup", &[]);
    let lit = SearchOptions {
        allow_literal_operators: true,
        ..SearchOptions::default()
    };
    expect_with(
        "song OR setup",
        &lit,
        &[
            "C:\\Users\\Me\\Downloads\\song.mp3",
            "C:\\Users\\Me\\Downloads\\Song Remix.MP3",
            "C:\\Users\\Me\\Downloads\\setup.exe",
        ],
    );
    expect_with("report AND NOT pdf", &lit, &[&doc("report 2023.docx")]);
}

#[test]
fn syn_012_no_excl() {
    expect("?no-!: !hit", &["D:\\Music\\!hit.mp3"]);
    expect("no-!:!hit", &["D:\\Music\\!hit.mp3"]);
    assert_eq!(run("!hit").len(), TREE.len() - 1);
}

#[test]
fn syn_015_019_modifier_spelling() {
    let want = [doc("Report.pdf")];
    let want: Vec<&str> = want.iter().map(String::as_str).collect();
    expect("case:Report", &want);
    expect("CASE:Report", &want);
    let both = [doc("Report.pdf"), "D:\\Backup\\report.pdf.bak".to_owned()];
    let both: Vec<&str> = both.iter().map(String::as_str).collect();
    expect("no-case:REPORT.PDF", &both);
    expect("nocase:REPORT.PDF", &both);
}

#[test]
fn syn_016_star_literal() {
    expect(
        "case*:Song Remix",
        &["C:\\Users\\Me\\Downloads\\Song Remix.MP3"],
    );
    expect(
        "regex*:^song remix",
        &["C:\\Users\\Me\\Downloads\\Song Remix.MP3"],
    );
}

#[test]
fn syn_018_global_modifiers() {
    expect("?case: Report", &[&doc("Report.pdf")]);
    // A global applies to the terms before it too.
    expect(
        "report ?case:",
        &[&doc("report 2023.docx"), "D:\\Backup\\report.pdf.bak"],
    );
    expect("?file: music", &[]);
    expect("?folder: music", &["D:\\Music"]);
}

#[test]
fn syn_020_modifiers_on_groups() {
    expect(
        "case:<Report|Song>",
        &[
            &doc("Report.pdf"),
            "C:\\Users\\Me\\Downloads\\Song Remix.MP3",
        ],
    );
}

#[test]
fn wildcards() {
    let mp3 = [
        "C:\\Users\\Me\\Downloads\\song.mp3",
        "C:\\Users\\Me\\Downloads\\Song Remix.MP3",
        "D:\\Music\\track01.mp3",
        "D:\\Music\\!hit.mp3",
    ];
    // WC-004: whole name.
    expect("*.mp3", &mp3);
    expect("*.mp?", &mp3);
    expect("*.mp", &[]);
    expect(
        "song*",
        &[
            "C:\\Users\\Me\\Downloads\\song.mp3",
            "C:\\Users\\Me\\Downloads\\Song Remix.MP3",
        ],
    );
    // WC-003
    expect(
        "????.mp3",
        &["C:\\Users\\Me\\Downloads\\song.mp3", "D:\\Music\\!hit.mp3"],
    );
    // WC-001 and WC-002 on paths.
    expect("C:\\Windows\\*.exe", &["C:\\Windows\\notepad.exe"]);
    expect(
        "C:\\Windows\\**.exe",
        &[
            "C:\\Windows\\notepad.exe",
            "C:\\Windows\\System32\\notepad.exe",
        ],
    );
    expect("\\*\\hosts", &[]);
    expect("**\\hosts", &["C:\\Windows\\System32\\drivers\\etc\\hosts"]);
    // WC-005: anywhere when the option is off.
    let anywhere = SearchOptions {
        match_whole_filename_with_wildcards: false,
        ..SearchOptions::default()
    };
    expect_with(
        "ong*mp",
        &anywhere,
        &[
            "C:\\Users\\Me\\Downloads\\song.mp3",
            "C:\\Users\\Me\\Downloads\\Song Remix.MP3",
        ],
    );
    // WC-007
    expect("no-wildcards:r*.", &["D:\\Music\\star*.txt"]);
    expect("r*.", &[]);
    let off = SearchOptions {
        wildcards: false,
        ..SearchOptions::default()
    };
    expect_with("r*.", &off, &["D:\\Music\\star*.txt"]);
}

#[test]
fn path_terms() {
    // PATH-001
    expect(
        "\\downloads",
        &[
            "C:\\Users\\Me\\Downloads",
            "C:\\Users\\Me\\Downloads\\song.mp3",
            "C:\\Users\\Me\\Downloads\\Song Remix.MP3",
            "C:\\Users\\Me\\Downloads\\setup.exe",
        ],
    );
    // PATH-002: a trailing `\` gives what is inside the folder.
    expect("c:\\windows\\media\\", &["C:\\Windows\\Media\\chord.wav"]);
    // PATH-003: without it, longer names match too.
    expect(
        "c:\\windows\\media",
        &[
            "C:\\Windows\\Media",
            "C:\\Windows\\Media\\chord.wav",
            "C:\\Windows\\Media2",
        ],
    );
    // PATH-004
    let sys = [
        "C:\\Windows\\System32",
        "C:\\Windows\\System32\\drivers",
        "C:\\Windows\\System32\\drivers\\etc",
        "C:\\Windows\\System32\\drivers\\etc\\hosts",
        "C:\\Windows\\System32\\notepad.exe",
    ];
    expect("path:system32", &sys);
    expect("\\:system32", &sys);
    expect("system32", &["C:\\Windows\\System32"]);
    let match_path = SearchOptions {
        match_path: true,
        ..SearchOptions::default()
    };
    expect_with("system32", &match_path, &sys);
    expect_with("no-path:system32", &match_path, &["C:\\Windows\\System32"]);
    expect(
        "system32\\drivers\\etc\\hosts",
        &["C:\\Windows\\System32\\drivers\\etc\\hosts"],
    );
    expect("tem32\\driv", &sys[1..4]);
    // PATH-005
    assert_eq!(run("d:").len(), 8);
    assert_eq!(run("d:|c:").len(), TREE.len());
    assert_eq!(run("!d:").len(), TREE.len() - 8);
    expect("d: mp3", &["D:\\Music\\track01.mp3", "D:\\Music\\!hit.mp3"]);
    // PATH-007
    expect(
        "\"c:\\program files\\\"",
        &["C:\\Program Files\\App", "C:\\Program Files\\App\\app.exe"],
    );
    // Anchored path terms use the full path.
    expect("startwith:d:\\backup\\", &["D:\\Backup\\report.pdf.bak"]);
    expect("whole:c:\\windows", &["C:\\Windows"]);
    expect("ww:\\me", &paths_under("C:\\Users\\Me"));
    expect("regex:^d:\\\\music\\\\t", &["D:\\Music\\track01.mp3"]);
}

fn paths_under(prefix: &str) -> Vec<&'static str> {
    TREE.iter()
        .map(|p| p.trim_end_matches('\\'))
        .filter(|p| p.starts_with(prefix))
        .collect()
}

#[test]
fn match_options_and_modifiers() {
    // OPT-001 / MOD-001
    let case = SearchOptions {
        match_case: true,
        ..SearchOptions::default()
    };
    expect_with("Report", &case, &[&doc("Report.pdf")]);
    expect(
        "case:report",
        &[&doc("report 2023.docx"), "D:\\Backup\\report.pdf.bak"],
    );
    // OPT-002 / MOD-011
    expect("ww:data", &[&doc("my_data.csv")]);
    let ww = SearchOptions {
        match_whole_word: true,
        ..SearchOptions::default()
    };
    expect_with("data", &ww, &[&doc("my_data.csv")]);
    expect(
        "data",
        &[
            &doc("my_data.csv"),
            &doc("database.db"),
            "C:\\Users\\Me\\AppData",
        ],
    );
    // OPT-004 / MOD-002
    expect("cafe", &[&doc("café menu.txt")]);
    expect("resume", &[&doc("Résumé.pdf")]);
    expect("RÉSUMÉ", &[&doc("Résumé.pdf")]);
    expect("diacritics:cafe", &[]);
    expect("diacritics:café", &[&doc("café menu.txt")]);
    // MOD-005, MOD-006
    expect("file:music", &[]);
    expect("folder:music", &["D:\\Music"]);
    expect("folder:", &paths_folders());
    // MOD-010
    expect("whole:report.pdf", &[&doc("Report.pdf")]);
    expect("wfn:report", &[]);
    // MOD-012, MOD-013
    expect(
        "startwith:rep",
        &[
            &doc("Report.pdf"),
            &doc("report 2023.docx"),
            "D:\\Backup\\report.pdf.bak",
        ],
    );
    expect(
        "^:rep",
        &[
            &doc("Report.pdf"),
            &doc("report 2023.docx"),
            "D:\\Backup\\report.pdf.bak",
        ],
    );
    expect("endwith:.pdf", &[&doc("Report.pdf"), &doc("Résumé.pdf")]);
    expect("$:.pdf", &[&doc("Report.pdf"), &doc("Résumé.pdf")]);
    // MOD-019
    expect(
        "regex:^song|^setup",
        &[
            "C:\\Users\\Me\\Downloads\\song.mp3",
            "C:\\Users\\Me\\Downloads\\Song Remix.MP3",
            "C:\\Users\\Me\\Downloads\\setup.exe",
        ],
    );
    expect(
        "case:regex:^Song",
        &["C:\\Users\\Me\\Downloads\\Song Remix.MP3"],
    );
    expect("regex:\\d{4}", &[&doc("report 2023.docx")]);
}

fn paths_folders() -> Vec<&'static str> {
    TREE.iter()
        .filter(|p| p.ends_with('\\'))
        .map(|p| p.trim_end_matches('\\'))
        .collect()
}

#[test]
fn malformed_syntax_is_literal_and_never_fails() {
    expect("size:>1gb", &[]);
    expect(
        "<report pdf",
        &[&doc("Report.pdf"), "D:\\Backup\\report.pdf.bak"],
    );
    expect("\"report 2023", &[&doc("report 2023.docx")]);
    expect("regex:(unclosed", &[]);
    expect("regex:a|b(", &[]);
    for text in [
        "|", "!", "<", ">", "\"", "<>", "!<>", "?", "*", "**", ":", "regex:", "??",
    ] {
        let _ = run(text);
    }
    assert_eq!(run("!<>"), Vec::<String>::new());
}

#[test]
fn refinement() {
    let store = build();
    let o = SearchOptions::default();
    let mut s = Searcher::new();
    let tok = CancelToken::never();
    let a = s.search(&store, Query::parse("repor", &o), &tok);
    assert!(matches!(a, SearchOutcome::Complete { refined: false, .. }));
    let b = s.search(&store, Query::parse("report", &o), &tok);
    let SearchOutcome::Complete { results, refined } = b else {
        panic!("cancelled")
    };
    assert!(refined);
    assert_eq!(results.to_ids(), naive::evaluate(&store, "report", &o));
    // Adding a term narrows; removing text does not.
    let c = s.search(&store, Query::parse("report pdf", &o), &tok);
    assert!(matches!(c, SearchOutcome::Complete { refined: true, .. }));
    let d = s.search(&store, Query::parse("repo", &o), &tok);
    assert!(matches!(d, SearchOutcome::Complete { refined: false, .. }));
    // Under OR or NOT only identical terms count.
    assert!(!Query::parse("!report", &o).narrows(&Query::parse("!repor", &o)));
    assert!(Query::parse("<a|b> c", &o).narrows(&Query::parse("<a|b>", &o)));
    assert!(!Query::parse("<ab|b>", &o).narrows(&Query::parse("<a|b>", &o)));
    // Settings must match.
    assert!(!Query::parse("case:report", &o).narrows(&Query::parse("repor", &o)));
    assert!(!Query::parse("*.mp3", &o).narrows(&Query::parse("*.mp", &o)));
    assert!(Query::parse("x", &o).narrows(&Query::parse("", &o)));
    // A changed store disables refinement.
    let mut store2 = store.clone();
    s.search(&store2, Query::parse("repor", &o), &tok);
    let root = store2.roots().next().expect("root");
    store2
        .insert(
            root,
            Name::new("report.new").expect("name"),
            Kind::File,
            &Meta::UNKNOWN,
        )
        .expect("insert");
    let e = s.search(&store2, Query::parse("report", &o), &tok);
    let SearchOutcome::Complete { results, refined } = e else {
        panic!("cancelled")
    };
    assert!(!refined);
    assert_eq!(results.to_ids(), naive::evaluate(&store2, "report", &o));
}

#[test]
fn cancellation() {
    let store = build();
    let o = SearchOptions::default();
    let epoch = SearchEpoch::new();
    let first = epoch.begin();
    assert!(!first.is_cancelled());
    let second = epoch.begin();
    assert!(first.is_cancelled());
    assert!(!second.is_cancelled());
    let q = Query::parse("\\downloads", &o);
    assert_eq!(q.search(&store, &first), Err(Cancelled));
    assert!(q.search(&store, &second).is_ok());
    let mut s = Searcher::new();
    assert!(matches!(
        s.search(&store, q.clone(), &first),
        SearchOutcome::Cancelled
    ));
    epoch.cancel_all();
    assert_eq!(q.search(&store, &second), Err(Cancelled));
}

#[test]
fn renamed_moved_and_deleted_entries() {
    let mut store = build();
    let find = |s: &Store, path: &str| {
        s.iter()
            .find(|&id| s.full_path(id) == path)
            .unwrap_or_else(|| panic!("{path}"))
    };
    // Rename (out-of-order names and dead pool space).
    let r = find(&store, &doc("Report.pdf"));
    store
        .rename(r, Name::new("Summary.pdf").expect("name"))
        .expect("rename");
    // Move an old folder under a newer one (breaks the parent order).
    let backup = find(&store, "D:\\Backup");
    let music = find(&store, "D:\\Music");
    let new = store
        .insert(
            music,
            Name::new("Archive").expect("name"),
            Kind::Folder,
            &Meta::UNKNOWN,
        )
        .expect("insert");
    store.move_entry(backup, new).expect("move");
    store
        .move_entry(find(&store, "C:\\Windows\\Media"), new)
        .expect("move");
    assert!(!store.parent_order_intact());
    assert!(!store.name_order_intact());
    store
        .delete(find(&store, &doc("database.db")))
        .expect("delete");
    let o = SearchOptions::default();
    for text in [
        "summary",
        "report",
        "pdf",
        "\\archive\\backup",
        "path:archive",
        "d:",
        "*.bak",
        "music\\archive",
        "\\media\\",
        "data",
        "regex:^s",
        "**\\backup\\*",
        "chord",
    ] {
        run_with(&store, text, &o);
    }
    expect_store(&store, "summary", &[&doc("Summary.pdf")]);
    expect_store(
        &store,
        "*.bak",
        &["D:\\Music\\Archive\\Backup\\report.pdf.bak"],
    );
    expect_store(
        &store,
        "\\archive\\media",
        &[
            "D:\\Music\\Archive\\Media",
            "D:\\Music\\Archive\\Media\\chord.wav",
        ],
    );
}

fn expect_store(store: &Store, text: &str, want: &[&str]) {
    let mut want: Vec<String> = want.iter().map(|s| (*s).to_owned()).collect();
    want.sort();
    assert_eq!(
        run_with(store, text, &SearchOptions::default()),
        want,
        "{text:?}"
    );
}

#[test]
fn large_chunks_and_long_names() {
    // More than one chunk, long names (two-byte varint headers), non-ASCII.
    let mut store = Store::default();
    let root = store
        .insert_root(Name::new("C:").expect("name"), &Meta::UNKNOWN)
        .expect("root");
    let dir = store
        .insert(
            root,
            Name::new("dir").expect("name"),
            Kind::Folder,
            &Meta::UNKNOWN,
        )
        .expect("dir");
    for i in 0..(CHUNK + 5000) {
        let name = match i % 7 {
            0 => format!("file{i}.txt"),
            1 => format!("{}{i}", "x".repeat(200)),
            2 => format!("Café{i}"),
            3 => format!("{}report{i}", "a".repeat(120)),
            _ => format!("n{i}"),
        };
        store
            .insert(
                dir,
                Name::new(&name).expect("name"),
                Kind::File,
                &Meta::UNKNOWN,
            )
            .expect("insert");
    }
    let o = SearchOptions::default();
    for text in [
        "cafe",
        "report",
        "x1",
        "\\dir\\n1",
        "*.txt",
        "ww:n12",
        "file1",
        "xa",
        "c",
    ] {
        let q = Query::parse(text, &o);
        let fast = q.search(&store, &CancelToken::never()).expect("complete");
        assert_eq!(fast.to_ids(), naive::evaluate(&store, text, &o), "{text}");
    }
    for s in [ScanStrategy::FoldThenMemmem, ScanStrategy::PackedPair] {
        set_scan_strategy(s);
        let q = Query::parse("report", &o);
        let n = q
            .search(&store, &CancelToken::never())
            .expect("complete")
            .len();
        assert_eq!(n, naive::evaluate(&store, "report", &o).len());
    }
}

/// Names may hold `\` through the API (never from NTFS); path terms then take
/// the general step, which must agree with the naive evaluator.
#[test]
fn names_containing_backslash() {
    let mut store = Store::default();
    let n = |s: &'static str| Name::new(s).expect("valid name");
    let m = &Meta::UNKNOWN;
    let root = store.insert_root(n("E:"), m).expect("root");
    let x = store.insert(root, n(r"x\src"), Kind::Folder, m).expect("x");
    store.insert(x, n("main.c"), Kind::File, m).expect("main");
    store.insert(x, n("other.c"), Kind::File, m).expect("other");
    store
        .insert(root, n(r"src\main.txt"), Kind::File, m)
        .expect("file");
    let src = store.insert(root, n("src"), Kind::Folder, m).expect("src");
    store
        .insert(src, n(r"main\deep"), Kind::File, m)
        .expect("deep");
    store
        .insert(src, n("mainly.rs"), Kind::File, m)
        .expect("mainly");
    let o = SearchOptions::default();
    for text in [
        r"\src\main",
        r"src\main",
        r"\src\",
        r"x\src\m",
        r"e:\x\src\main.c",
        r"main\deep",
        r"\deep",
        r"c\main",
    ] {
        let q = Query::parse(text, &o);
        let fast = q.search(&store, &CancelToken::never()).expect("complete");
        let want = naive::evaluate(&store, text, &o);
        assert_eq!(fast.to_ids(), want, "{text}");
    }
    // E:\x\src\main.c, E:\src\main.txt, E:\src\main\deep, E:\src\mainly.rs
    assert_eq!(run_with(&store, r"\src\main", &o).len(), 4);
}

// ----- M3.1b: functions on names and the tree ------------------------------

#[test]
fn fn_030_032_name_stem_full_path() {
    expect("name:windows", &["C:\\Windows"]);
    expect("full-path:music\\track", &["D:\\Music\\track01.mp3"]);
    // FN-031: the stem of a file drops the last extension only.
    expect("stem:pdf", &["D:\\Backup\\report.pdf.bak"]);
    expect("stem:media", &["C:\\Windows\\Media", "C:\\Windows\\Media2"]);
    expect("case:stem:Report", &[&doc("Report.pdf")]);
}

#[test]
fn fn_033_036_parent_location_ancestor() {
    let windows = [
        "C:\\Windows\\System32",
        "C:\\Windows\\notepad.exe",
        "C:\\Windows\\Media",
        "C:\\Windows\\Media2",
    ];
    expect("parent:C:\\Windows", &windows);
    expect("parent:\"c:\\windows\\\"", &windows);
    expect(
        "parent:C:\\",
        &["C:\\Windows", "C:\\Program Files", "C:\\Users"],
    );
    expect("parent:C:\\Win", &[]);
    expect("parent:C:\\Win*", &windows);
    expect(
        "ancestor:C:\\Windows\\System32",
        &[
            "C:\\Windows\\System32\\drivers",
            "C:\\Windows\\System32\\drivers\\etc",
            "C:\\Windows\\System32\\drivers\\etc\\hosts",
            "C:\\Windows\\System32\\notepad.exe",
        ],
    );
    // FN-033: the parent's path contains the text; the folder itself is out.
    expect(
        "location:system32",
        &[
            "C:\\Windows\\System32\\drivers",
            "C:\\Windows\\System32\\drivers\\etc",
            "C:\\Windows\\System32\\drivers\\etc\\hosts",
            "C:\\Windows\\System32\\notepad.exe",
        ],
    );
    expect(
        "parent-name:music",
        &[
            "D:\\Music\\a|b.txt",
            "D:\\Music\\track01.mp3",
            "D:\\Music\\!hit.mp3",
            "D:\\Music\\star*.txt",
        ],
    );
    // A part of the name, as in Everything (M3.2c).
    expect(
        "parent-name:mus",
        &[
            "D:\\Music\\a|b.txt",
            "D:\\Music\\track01.mp3",
            "D:\\Music\\!hit.mp3",
            "D:\\Music\\star*.txt",
        ],
    );
    let me: Vec<String> = TREE
        .iter()
        .filter(|t| t.starts_with("C:\\Users\\Me\\") && **t != "C:\\Users\\Me\\")
        .map(|t| String::from(t.trim_end_matches('\\')))
        .collect();
    let mut me: Vec<&str> = me.iter().map(String::as_str).collect();
    // A part of the name: `Media` counts too (M3.2c, as Everything).
    me.push("C:\\Windows\\Media\\chord.wav");
    expect("ancestor-name:me", &me);
    expect(
        "ancestor-name:me file: *.pdf",
        &[&doc("Report.pdf"), &doc("Résumé.pdf")],
    );
}

#[test]
fn fn_037_041_root_children_descendants_siblings() {
    expect("root:", &["C:", "D:"]);
    expect("child:hosts", &["C:\\Windows\\System32\\drivers\\etc"]);
    expect(
        "child:*.exe",
        &[
            "C:\\Windows\\System32",
            "C:\\Windows",
            "C:\\Program Files\\App",
            "C:\\Users\\Me\\Downloads",
        ],
    );
    expect("child-folder:media*", &["C:\\Windows"]);
    expect("child-file:media", &[]);
    expect(
        "descendant:hosts",
        &[
            "C:",
            "C:\\Windows",
            "C:\\Windows\\System32",
            "C:\\Windows\\System32\\drivers",
            "C:\\Windows\\System32\\drivers\\etc",
        ],
    );
    expect(
        "descendant-file:*.mp3",
        &[
            "C:",
            "C:\\Users",
            "C:\\Users\\Me",
            "C:\\Users\\Me\\Downloads",
            "D:",
            "D:\\Music",
        ],
    );
    expect(
        "sibling:setup.exe",
        &[
            "C:\\Users\\Me\\Downloads\\song.mp3",
            "C:\\Users\\Me\\Downloads\\Song Remix.MP3",
        ],
    );
    expect(
        "sibling-folder:media",
        &[
            "C:\\Windows\\System32",
            "C:\\Windows\\notepad.exe",
            "C:\\Windows\\Media2",
        ],
    );
    expect("sibling-file:media", &[]);
    expect("empty:", &["C:\\Windows\\Media2"]);
    expect("!child: folder:", &["C:\\Windows\\Media2"]);
    expect(
        "child:",
        &[
            "C:",
            "C:\\Windows",
            "C:\\Windows\\System32",
            "C:\\Windows\\System32\\drivers",
            "C:\\Windows\\System32\\drivers\\etc",
            "C:\\Windows\\Media",
            "C:\\Program Files",
            "C:\\Program Files\\App",
            "C:\\Users",
            "C:\\Users\\Me",
            "C:\\Users\\Me\\Downloads",
            "C:\\Users\\Me\\Documents",
            "C:\\Users\\Me\\AppData",
            "C:\\Users\\Me\\AppData\\Local",
            "D:",
            "D:\\Music",
            "D:\\Backup",
        ],
    );
}

#[test]
fn fn_012_016_lengths_depths_counts() {
    expect("len:2", &["C:", "D:", "C:\\Users\\Me"]);
    expect("name-length:>15", &[&doc("report 2023.docx")]);
    expect("full-path-length:<=3", &["C:", "D:"]);
    expect("fullpathlen:10", &["C:\\Windows"]);
    expect("depth:0", &["C:", "D:"]);
    expect(
        "parents:1",
        &[
            "C:\\Windows",
            "C:\\Program Files",
            "C:\\Users",
            "D:\\Music",
            "D:\\Backup",
        ],
    );
    expect(
        "parent-count:>=5",
        &[
            "C:\\Windows\\System32\\drivers\\etc\\hosts",
            "C:\\Users\\Me\\AppData\\Local\\cache.bin",
        ],
    );
    expect(
        "child-count:3",
        &["C:", "C:\\Users\\Me", "C:\\Users\\Me\\Downloads"],
    );
    expect(
        "child-file-count:>3",
        &["C:\\Users\\Me\\Documents", "D:\\Music"],
    );
    expect("child-folder-count:2", &["D:"]);
    expect("descendant-count:>20", &["C:"]);
    expect("descendant-count:29", &["C:"]);
    expect("descendant-folder-count:4", &["C:\\Users\\Me"]);
    expect(
        "descendant-file-count:1 folder:",
        &[
            "C:\\Windows\\System32\\drivers",
            "C:\\Windows\\System32\\drivers\\etc",
            "C:\\Windows\\Media",
            "C:\\Program Files",
            "C:\\Program Files\\App",
            "C:\\Users\\Me\\AppData",
            "C:\\Users\\Me\\AppData\\Local",
            "D:\\Backup",
        ],
    );
    // Files have no child counts.
    expect(
        "child-count:unknown file:hosts",
        &["C:\\Windows\\System32\\drivers\\etc\\hosts"],
    );
    // No MFT columns in this store: file ids are unknown.
    expect("file-id:", &[]);
    expect("frn:0x5", &[]);
    assert_eq!(run("file-id:unknown").len(), TREE.len());
    expect("depth:abc", &["C:", "D:"]);
}

#[test]
fn tree_functions_follow_edits() {
    let mut store = build();
    let id = |s: &Store, path: &str| {
        s.iter()
            .find(|&e| s.full_path(e) == path)
            .expect("entry exists")
    };
    let hosts = id(&store, "C:\\Windows\\System32\\drivers\\etc\\hosts");
    let media2 = id(&store, "C:\\Windows\\Media2");
    store.move_entry(hosts, media2).expect("move");
    let o = SearchOptions::default();
    assert_eq!(
        run_with(&store, "empty:", &o),
        ["C:\\Windows\\System32\\drivers\\etc"]
    );
    assert_eq!(run_with(&store, "child:hosts", &o), ["C:\\Windows\\Media2"]);
    assert_eq!(
        run_with(&store, "depth:3 <hosts | drivers>", &o),
        [
            "C:\\Windows\\Media2\\hosts",
            "C:\\Windows\\System32\\drivers"
        ]
    );
    let sys = id(&store, "C:\\Windows\\System32");
    let users = id(&store, "C:\\Users");
    store.move_entry(sys, users).expect("move");
    assert_eq!(
        run_with(&store, "ancestor:c:\\users\\system32 file:", &o),
        ["C:\\Users\\System32\\notepad.exe"]
    );
    assert_eq!(
        run_with(&store, "parent-count:>=4 etc", &o),
        ["C:\\Users\\System32\\drivers\\etc"]
    );
}
