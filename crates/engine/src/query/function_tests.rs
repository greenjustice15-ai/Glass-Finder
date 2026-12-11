//! Function terms evaluated over a small store with metadata: expected
//! results, and the optimised evaluator against the naive one.

use super::*;
use crate::index::store::{
    ColumnConfig, EntryId, Kind, Meta, Name, UNKNOWN_ATTRIBUTES, UNKNOWN_U64,
};

const KB: u64 = 1024;
const MB: u64 = 1024 * 1024;
/// 100 ns ticks per day.
const DAY: u64 = 864_000_000_000;
/// 2026-12-09 00:00 UTC.
const DEC_9: u64 = 134_412_480_000_000_000;

/// Now: 2026-12-09 15:30 UTC, in UTC.
fn ctx() -> DateContext {
    DateContext::fixed(DEC_9 + DAY / 24 * 15 + DAY / 48, 0)
}

struct Entry {
    path: &'static str,
    size: u64,
    modified: u64,
    attributes: u32,
}

const fn e(path: &'static str, size: u64, modified: u64, attributes: u32) -> Entry {
    Entry {
        path,
        size,
        modified,
        attributes,
    }
}

const U: u64 = UNKNOWN_U64;
const UA: u32 = UNKNOWN_ATTRIBUTES;

/// A trailing `\` marks a folder; parents come first. Folder sizes are
/// computed by the store (the sizes given here are ignored).
const TREE: &[Entry] = &[
    e("C:\\", U, U, 0x16),
    e("C:\\Docs\\", 3 * MB, DEC_9 - 400 * DAY, 0x10),
    e("C:\\Docs\\report.pdf", 2 * MB + 5, DEC_9 + DAY / 2, 0x20),
    e("C:\\Docs\\notes.TXT", 1500, DEC_9 - DAY + 1, 0x21),
    e("C:\\Docs\\empty.txt", 0, DEC_9 - 30 * DAY, 0x20),
    e("C:\\Docs\\README", 1024, DEC_9 - 365 * DAY, 0x1),
    e("C:\\Docs\\.gitignore", 10, U, 0x22),
    e("C:\\Docs\\folder.txt\\", 0, DEC_9 - 2 * DAY, 0x10),
    e("C:\\Docs\\photo.JPG", 5 * MB, DEC_9 - 8 * DAY, UA),
    e("C:\\Docs\\archive.tar.gz", U, DEC_9 - 3 * DAY, 0x26),
    e("C:\\Docs\\clip.jpeg", 200 * KB, DEC_9 + 2 * DAY, 0x20),
];

fn build() -> Store {
    let mut store = Store::new(ColumnConfig::ALL);
    let mut ids: Vec<(&str, EntryId)> = Vec::new();
    for x in TREE {
        let folder = x.path.ends_with('\\');
        let p = x.path.trim_end_matches('\\');
        let (parent, name) = match p.rfind('\\') {
            Some(i) => (Some(&p[..i]), &p[i + 1..]),
            None => (None, p),
        };
        let meta = Meta {
            size: x.size,
            date_modified: x.modified,
            date_created: x.modified,
            date_accessed: U,
            attributes: x.attributes,
        };
        let name = Name::new(name).expect("valid name");
        let id = match parent {
            None => store.insert_root(name, &meta).expect("root"),
            Some(pp) => {
                let &(_, pid) = ids.iter().find(|(q, _)| *q == pp).expect("parent first");
                let kind = if folder { Kind::Folder } else { Kind::File };
                store.insert(pid, name, kind, &meta).expect("insert")
            }
        };
        ids.push((p, id));
    }
    store
}

fn names(store: &Store, text: &str) -> Vec<String> {
    let o = SearchOptions::default();
    let fast = Query::parse_at(text, &o, &ctx())
        .search(store, &CancelToken::never())
        .expect("not cancelled")
        .to_ids();
    let slow = naive::evaluate_at(store, text, &o, &ctx());
    assert_eq!(fast, slow, "optimised and naive differ for {text:?}");
    let mut v: Vec<String> = fast
        .iter()
        .map(|&id| store.name(EntryId::new(id)).to_string())
        .collect();
    v.sort();
    v
}

fn expect(text: &str, want: &[&str]) {
    let store = build();
    let mut want: Vec<String> = want.iter().map(|s| (*s).to_owned()).collect();
    want.sort();
    assert_eq!(names(&store, text), want, "query {text:?}");
}

#[test]
fn size_function() {
    // FN-010, SIZE-001 to SIZE-005, CMP-001 to CMP-009
    expect("size:1kb", &["README", "notes.TXT"]);
    expect("size:=1kb", &["README"]);
    expect("size:>1mb", &["C:", "report.pdf", "photo.JPG", "Docs"]);
    expect("size:2mb", &["report.pdf"]);
    expect("size:<1kb", &["empty.txt", ".gitignore", "folder.txt"]);
    expect("size:empty", &["empty.txt", "folder.txt"]);
    expect(
        "size:",
        &[
            "C:",
            "Docs",
            "report.pdf",
            "notes.TXT",
            "README",
            ".gitignore",
            "photo.JPG",
            "clip.jpeg",
        ],
    );
    expect("size:unknown", &["archive.tar.gz"]);
    expect("size:1kb..200kb", &["README", "notes.TXT", "clip.jpeg"]);
    expect("size:10;0", &["empty.txt", ".gitignore", "folder.txt"]);
    expect("file:size:<1kb", &["empty.txt", ".gitignore"]);
    expect(
        "!size:>=1kb",
        &["empty.txt", ".gitignore", "folder.txt", "archive.tar.gz"],
    );
    // An unreadable value is 0 (M3.2c, as Everything).
    expect("size:abc", &["empty.txt", "folder.txt"]);
    expect("size:abc | readme", &["README", "empty.txt", "folder.txt"]);
}

#[test]
fn date_functions() {
    // FN-001, FN-002, DATE-001, DATE-013
    expect("dm:today", &["report.pdf"]);
    expect("dm:yesterday", &["notes.TXT"]);
    expect("dc:yesterday", &["notes.TXT"]);
    expect("dm:>today", &["clip.jpeg"]);
    expect(
        "dm:thisweek",
        &["report.pdf", "notes.TXT", "folder.txt", "clip.jpeg"],
    );
    expect(
        "dm:pastweek",
        &["report.pdf", "notes.TXT", "folder.txt", "archive.tar.gz"],
    );
    expect("dm:<2026", &["Docs", "README"]);
    expect("dm:2025-12-09", &["README"]);
    expect("dm:unknown", &["C:", ".gitignore"]);
    expect(
        "da:unknown",
        &[
            "C:",
            "Docs",
            "report.pdf",
            "notes.TXT",
            "empty.txt",
            "README",
            ".gitignore",
            "folder.txt",
            "photo.JPG",
            "archive.tar.gz",
            "clip.jpeg",
        ],
    );
    expect("da:today", &[]);
    expect("dm:nonsense", &[]);
}

#[test]
fn attribute_function() {
    // FN-060, ATTR-001 to ATTR-004
    expect("attrib:H", &["C:", ".gitignore", "archive.tar.gz"]);
    expect("attributes:hs", &["C:", "archive.tar.gz"]);
    expect("attr:R", &["notes.TXT", "README"]);
    expect("attrib:D", &["C:", "Docs", "folder.txt"]);
    // Everything ignores `!` inside the value (M3.2c); `!attrib:` negates.
    expect(
        "attrib:!A file:",
        &[
            ".gitignore",
            "archive.tar.gz",
            "clip.jpeg",
            "empty.txt",
            "notes.TXT",
            "report.pdf",
        ],
    );
    expect("!attrib:A file:", &["README", "photo.JPG"]);
    expect("attrib:0x21", &["notes.TXT"]);
    expect(
        "attrib:R;S",
        &["C:", "notes.TXT", "README", "archive.tar.gz"],
    );
    expect("attrib:Z", &[]);
}

#[test]
fn extension_functions() {
    // FN-042, FN-043
    expect("ext:txt", &["notes.TXT", "empty.txt"]);
    expect("case:ext:txt", &["empty.txt"]);
    expect("ext:jpg;jpeg", &["photo.JPG", "clip.jpeg"]);
    expect("ext:*.pdf;.gz", &["report.pdf", "archive.tar.gz"]);
    expect("ext:jp*", &["photo.JPG", "clip.jpeg"]);
    expect("ext:j?g", &["photo.JPG"]);
    expect("ext:gitignore", &[".gitignore"]);
    // Folders have no extension and never match (M3.2c, as Everything).
    expect("ext:", &["README"]);
    expect("folder:ext:", &[]);
    expect("extension:txt;pdf", &[]);
    // A value with a dot compares with the last dotted parts (M3.2c).
    expect("extension:tar.gz", &["archive.tar.gz"]);
    expect(
        "!ext:txt file:",
        &[
            "report.pdf",
            "README",
            ".gitignore",
            "photo.JPG",
            "archive.tar.gz",
            "clip.jpeg",
        ],
    );
}

#[test]
fn functions_combine_with_text_and_groups() {
    expect("doc* size:>1mb", &["Docs"]);
    expect(
        "<ext:txt | ext:pdf> size:>1kb",
        &["report.pdf", "notes.TXT"],
    );
    expect("<size:>1mb>", &["C:", "report.pdf", "photo.JPG", "Docs"]);
    expect("report | dm:yesterday", &["report.pdf", "notes.TXT"]);
}

#[test]
fn stores_without_the_columns() {
    // Columns that are not indexed read as unknown.
    let mut store = Store::new(ColumnConfig::DEFAULT);
    let root = store
        .insert_root(Name::new("C:").expect("valid"), &Meta::UNKNOWN)
        .expect("root");
    let meta = Meta {
        size: 5,
        date_modified: DEC_9,
        date_created: DEC_9,
        date_accessed: DEC_9,
        attributes: 0x20,
    };
    store
        .insert(root, Name::new("a.txt").expect("valid"), Kind::File, &meta)
        .expect("insert");
    assert_eq!(names(&store, "attrib:A"), Vec::<String>::new());
    assert_eq!(names(&store, "dc:unknown"), ["C:", "a.txt"]);
    assert_eq!(names(&store, "dc:>2000"), Vec::<String>::new());
    // Folder sizes are the store's sums.
    assert_eq!(names(&store, "size:5"), ["C:", "a.txt"]);
}

#[test]
fn number_terms_refine() {
    let o = SearchOptions::default();
    let q = |t: &str| Query::parse_at(t, &o, &ctx());
    assert!(q("size:>10mb").narrows(&q("size:>1mb")));
    assert!(q("size:>1mb foo").narrows(&q("size:>1mb")));
    assert!(!q("size:>1mb").narrows(&q("size:>10mb")));
    assert!(!q("dm:2024").narrows(&q("size:>1mb")));
    assert!(q("attrib:Q").narrows(&q("anything")));
}

// ----- M3.1c: date parts, wildcard dates, metric sizes ----------------------

/// Every entry with a modification date.
const DATED: &[&str] = &[
    "Docs",
    "report.pdf",
    "notes.TXT",
    "empty.txt",
    "README",
    "folder.txt",
    "photo.JPG",
    "archive.tar.gz",
    "clip.jpeg",
];

#[test]
fn date_part_functions() {
    // FN-001 to FN-003, DATE-015
    expect("dmyear:2025", &["Docs", "README"]);
    expect("date-modified-year:<2026", &["Docs", "README"]);
    expect("dmmonth:11", &["Docs", "empty.txt"]);
    expect("dmmonth:nov", &["Docs", "empty.txt"]);
    expect("dmday:9", &["report.pdf", "README", "empty.txt"]);
    expect("dmday:9th", &["report.pdf", "README", "empty.txt"]);
    expect("dmdow:sunday", &["archive.tar.gz"]);
    expect("dmdayofweek:0", &["archive.tar.gz"]);
    expect(
        "dmdow:monday..tuesday",
        &[
            "Docs",
            "notes.TXT",
            "empty.txt",
            "README",
            "folder.txt",
            "photo.JPG",
        ],
    );
    expect("dmhour:12", &["report.pdf"]);
    expect("dmhour:12pm", &["report.pdf"]);
    expect("dmhour:>0", &["report.pdf"]);
    expect("dmtime:11am..1pm", &["report.pdf"]);
    let midnight: Vec<&str> = DATED
        .iter()
        .copied()
        .filter(|n| *n != "report.pdf")
        .collect();
    expect("dmtime:00:00:00", &midnight);
    expect("dmhour:0", &midnight);
    expect("dmdate:2026-12-09", &["report.pdf"]);
    expect("dmdate:today", &["report.pdf"]);
    expect("dmdate:yesterday", &["notes.TXT"]);
    expect(
        "dmdate:>=2026-12-08",
        &["report.pdf", "notes.TXT", "clip.jpeg"],
    );
    expect("dcyear:2025", &["Docs", "README"]);
    expect(
        "date-created-month:12 file:",
        &[
            "report.pdf",
            "notes.TXT",
            "README",
            "photo.JPG",
            "archive.tar.gz",
            "clip.jpeg",
        ],
    );
    expect("dayear:2025", &[]);
    assert_eq!(names(&build(), "dayear:unknown").len(), TREE.len());
    expect("dmyear:unknown", &["C:", ".gitignore"]);
    expect("!dmyear:2026", &["C:", ".gitignore", "Docs", "README"]);
    expect("dmyear:!2026", &["Docs", "README"]);
    expect("dmmonth:13", &[]);
    expect("dmyear:", DATED);
}

#[test]
fn wildcard_date_values() {
    // DATE-008
    expect("dm:*-12-09", &["report.pdf", "README"]);
    expect(
        "dm:2026-12-*",
        &[
            "report.pdf",
            "notes.TXT",
            "folder.txt",
            "photo.JPG",
            "archive.tar.gz",
            "clip.jpeg",
        ],
    );
    expect("dm:2026-*-09", &["report.pdf", "empty.txt"]);
    expect("dm:*-*-*T12", &["report.pdf"]);
    expect("dm:*-12-09;2026-11", &["report.pdf", "README", "empty.txt"]);
    expect("dm:*", DATED);
    // Not a wildcard date: an unreadable date is 0, so every date is later.
    expect(
        "dm:>*-12",
        &[
            "Docs",
            "README",
            "archive.tar.gz",
            "clip.jpeg",
            "empty.txt",
            "folder.txt",
            "notes.TXT",
            "photo.JPG",
            "report.pdf",
        ],
    );
    expect("dm:*-13-*", &[]);
}

#[test]
fn date_parts_in_a_time_zone() {
    // One hour west of UTC every midnight entry moves to the day before, 23:00.
    let store = build();
    let o = SearchOptions::default();
    let west = DateContext::fixed(ctx().now(), -3600);
    let run = |text: &str| {
        let fast = Query::parse_at(text, &o, &west)
            .search(&store, &CancelToken::never())
            .expect("not cancelled")
            .to_ids();
        assert_eq!(
            fast,
            naive::evaluate_at(&store, text, &o, &west),
            "{text:?}"
        );
        let mut v: Vec<String> = fast
            .iter()
            .map(|&id| store.name(EntryId::new(id)).to_string())
            .collect();
        v.sort();
        v
    };
    assert_eq!(run("dmday:7"), ["notes.TXT"]);
    assert_eq!(run("dmhour:11"), ["report.pdf"]);
    assert_eq!(run("dmdow:saturday"), ["archive.tar.gz"]);
    assert_eq!(run("dm:*-12-08"), ["README"]);
}

#[test]
fn metric_modifier() {
    // MOD-026, SIZE-003
    expect("size:=1kb", &["README"]);
    expect("metric:size:=1kb", &[]);
    expect("metric:size:=1000", &[]);
    expect("metric:size:1.5kb", &["notes.TXT"]);
    expect("size:1.5kb", &[]);
    expect("metric:size:2mb", &["report.pdf"]);
    expect("metric:size:1kib", &["README", "notes.TXT"]);
    expect("nometric:size:=1kb", &["README"]);
}
