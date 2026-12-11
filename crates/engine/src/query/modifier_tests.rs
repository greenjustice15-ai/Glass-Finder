//! M3.1d: the remaining modifiers, entities, extended wildcards and the
//! built-in macros, evaluated over a small tree: expected results, and the
//! optimised evaluator against the naive one.

use super::*;
use crate::index::store::{EntryId, Kind, Meta, Name};
use crate::results::{Highlighter, Range16};

/// Names under `C:\Docs`; a trailing `\` marks a folder.
const NAMES: &[&str] = &[
    "re-port.txt",
    "report.txt",
    "my report.doc",
    "prep.txt",
    "the report v1.2.pdf",
    "Re Port.PDF",
    "file1.txt",
    "fileA.txt",
    "file12.txt",
    "a*b.txt",
    "axb.txt",
    "a?b.txt",
    "a|b.txt",
    "x<y>.txt",
    "[draft].txt",
    "#1.txt",
    "song.mp3",
    "clip.mkv",
    "pic.png",
    "tool.exe",
    "pack.zip",
    "notes.md",
    "sub\\",
];

fn build() -> Store {
    let mut store = Store::default();
    let root = store
        .insert_root(Name::new("C:").expect("name"), &Meta::UNKNOWN)
        .expect("root");
    let docs = store
        .insert(
            root,
            Name::new("Docs").expect("name"),
            Kind::Folder,
            &Meta::UNKNOWN,
        )
        .expect("docs");
    let mut sub = None;
    for &n in NAMES {
        let folder = n.ends_with('\\');
        let kind = if folder { Kind::Folder } else { Kind::File };
        let name = Name::new(n.trim_end_matches('\\')).expect("name");
        let id = store
            .insert(docs, name, kind, &Meta::UNKNOWN)
            .expect("insert");
        if folder {
            sub = Some(id);
        }
    }
    let sub = sub.expect("sub");
    store
        .insert(
            sub,
            Name::new("deep.txt").expect("name"),
            Kind::File,
            &Meta::UNKNOWN,
        )
        .expect("deep");
    store
}

fn run_with(text: &str, o: &SearchOptions) -> Vec<String> {
    let store = build();
    let fast = Query::parse(text, o)
        .search(&store, &CancelToken::never())
        .expect("not cancelled")
        .to_ids();
    let slow = naive::evaluate(&store, text, o);
    assert_eq!(fast, slow, "optimised vs naive for {text:?}");
    let mut v: Vec<String> = fast
        .iter()
        .map(|&i| store.name(EntryId::new(i)).to_string())
        .collect();
    v.sort();
    v
}

fn expect_with(text: &str, o: &SearchOptions, want: &[&str]) {
    let mut want: Vec<String> = want.iter().map(|s| (*s).to_owned()).collect();
    want.sort();
    assert_eq!(run_with(text, o), want, "query {text:?}");
}

fn expect(text: &str, want: &[&str]) {
    expect_with(text, &SearchOptions::default(), want);
}

#[test]
fn prefix_and_suffix() {
    // OPT-005, OPT-006, MOD-008, MOD-009
    expect("prefix:port", &["re-port.txt", "Re Port.PDF"]);
    expect("suffix:re", &["re-port.txt", "Re Port.PDF"]);
    expect(
        "suffix:port",
        &[
            "re-port.txt",
            "report.txt",
            "my report.doc",
            "the report v1.2.pdf",
            "Re Port.PDF",
        ],
    );
    expect("prefix:suffix:port", &["re-port.txt", "Re Port.PDF"]);
    assert_eq!(
        run_with("prefix:no-prefix:port", &SearchOptions::default()),
        run_with("port", &SearchOptions::default())
    );
    let o = SearchOptions {
        match_prefix: true,
        ..SearchOptions::default()
    };
    let rep = ["report.txt", "my report.doc", "the report v1.2.pdf"];
    expect_with("rep", &o, &rep);
    expect_with("no-prefix:rep", &o, &[&rep[..], &["prep.txt"]].concat());
    // A whole-name wildcard term starts at the start of the name, a word
    // edge: the rule changes nothing there.
    expect(
        "prefix:*port*",
        &[
            "re-port.txt",
            "report.txt",
            "my report.doc",
            "the report v1.2.pdf",
            "Re Port.PDF",
        ],
    );
}

#[test]
fn ignore_punctuation_and_white_space() {
    // OPT-007, OPT-008, MOD-003, MOD-004
    expect(
        "nopunc:report",
        &[
            "re-port.txt",
            "report.txt",
            "my report.doc",
            "the report v1.2.pdf",
        ],
    );
    expect(
        "ignore-punctuation:re-port",
        &[
            "re-port.txt",
            "report.txt",
            "my report.doc",
            "the report v1.2.pdf",
        ],
    );
    expect("nopunc:v12", &["the report v1.2.pdf"]);
    expect(
        "nows:report",
        &[
            "report.txt",
            "my report.doc",
            "the report v1.2.pdf",
            "Re Port.PDF",
        ],
    );
    expect(
        "nows:\"re port\"",
        &[
            "report.txt",
            "my report.doc",
            "the report v1.2.pdf",
            "Re Port.PDF",
        ],
    );
    expect("nopunc:nows:reportpdf", &["Re Port.PDF"]);
    expect("nopunc:whole:reporttxt", &["re-port.txt", "report.txt"]);
    // The `.` of `*.txt` folds away too.
    let txt = [
        "re-port.txt",
        "report.txt",
        "prep.txt",
        "file1.txt",
        "fileA.txt",
        "file12.txt",
        "a*b.txt",
        "axb.txt",
        "a?b.txt",
        "a|b.txt",
        "x<y>.txt",
        "[draft].txt",
        "#1.txt",
        "deep.txt",
    ];
    expect("nopunc:*.txt", &txt);
    expect("nopunc:*txt", &txt);
    let o = SearchOptions {
        ignore_punctuation: true,
        ignore_whitespace: true,
        ..SearchOptions::default()
    };
    expect_with("reportpdf", &o, &["Re Port.PDF"]);
    expect_with(
        "no-ignore-punctuation:no-ignore-whitespace:reportpdf",
        &o,
        &[],
    );
    // A path term keeps its separators.
    expect("nopunc:docs\\reporttxt", &["re-port.txt", "report.txt"]);
    // `stem:` without the name prefilter.
    expect(
        "nopunc:stem:report",
        &[
            "re-port.txt",
            "report.txt",
            "my report.doc",
            "the report v1.2.pdf",
        ],
    );
}

#[test]
fn extended_wildcards() {
    // WC-006: only with an explicit `wildcards:`.
    expect("wildcards:file#.txt", &["file1.txt"]);
    expect("wildcards:file##.txt", &["file12.txt"]);
    expect("file#.txt", &[]);
    expect("wildcards:file[a-c].txt", &["fileA.txt"]);
    expect("case:wildcards:file[a-c].txt", &[]);
    expect("wildcards:file[!a]*.txt", &["file1.txt", "file12.txt"]);
    expect("wildcards:file[1a].txt", &["file1.txt", "fileA.txt"]);
    expect("wildcards:[[]draft].txt", &["[draft].txt"]);
    expect("wildcards:[#]1.txt", &["#1.txt"]);
    // An unclosed `[` is literal; `#` anywhere.
    expect("wildcards:[draft", &[]);
    expect("wildcards:[draft*", &["[draft].txt"]);
    expect(
        "wildcards:*#*",
        &[
            "file1.txt",
            "file12.txt",
            "#1.txt",
            "the report v1.2.pdf",
            "song.mp3",
        ],
    );
    // `\` escapes the next character (M3.2c, as Everything), so `\\` is
    // the path separator; a class never matches `\`.
    expect("wildcards:c:\\\\docs\\\\sub[!x]deep.txt", &[]);
    expect("wildcards:c:\\\\docs\\\\sub\\\\#*", &[]);
    expect("wildcards:c:\\\\docs\\\\sub\\\\*", &["deep.txt"]);
    expect("wildcards:c:\\docs\\sub\\*", &[]);
    expect("wildcards:\\[draft].txt", &["[draft].txt"]);
    expect("wildcards:\\deep.txt", &["deep.txt"]);
    // A wildcard path pattern may start at any path component.
    expect("*\\sub\\*", &["deep.txt"]);
    expect("path:deep.*", &["deep.txt"]);
}

#[test]
fn star_all() {
    // WC-008
    expect("c:\\docs*deep.txt", &[]);
    expect("star-all:c:\\docs*deep.txt", &["deep.txt"]);
    expect("starall:c:\\docs*deep.txt", &["deep.txt"]);
    expect("c:\\docs**deep.txt", &["deep.txt"]);
}

#[test]
fn entities() {
    // SYN-014
    expect("a&ast:b", &["a*b.txt"]);
    expect("a&AST:b", &["a*b.txt"]);
    expect("a&quest:b", &["a?b.txt"]);
    expect("a&vert:b", &["a|b.txt"]);
    expect("x&lt:y&gt:", &["x<y>.txt"]);
    expect("my&sp:report", &["my report.doc"]);
    expect("&#x23:1", &["#1.txt"]);
    expect("&#35:1", &["#1.txt"]);
    expect("&#42:b", &["a*b.txt"]);
    expect("wildcards:&#91:draft&#93:*", &["[draft].txt"]);
    // A wildcard term with an entity-made literal.
    expect("a&ast:*", &["a*b.txt"]);
    expect("*&quest:*", &["a?b.txt"]);
    // An unknown entity is literal text.
    expect("&nope:", &[]);
    expect("ext:&ast:", &[]);
}

#[test]
fn macros() {
    // FLT-002, FLT-003, FLT-009
    expect("audio:", &["song.mp3"]);
    expect("video:", &["clip.mkv"]);
    expect("image:", &["pic.png"]);
    expect("pic:", &["pic.png"]);
    expect("exe:", &["tool.exe"]);
    expect("zip:", &["pack.zip"]);
    expect(
        "doc:",
        &[
            "re-port.txt",
            "report.txt",
            "my report.doc",
            "prep.txt",
            "the report v1.2.pdf",
            "Re Port.PDF",
            "file1.txt",
            "fileA.txt",
            "file12.txt",
            "a*b.txt",
            "axb.txt",
            "a?b.txt",
            "a|b.txt",
            "x<y>.txt",
            "[draft].txt",
            "#1.txt",
            "notes.md",
            "deep.txt",
        ],
    );
    expect("audio:|video:", &["song.mp3", "clip.mkv"]);
    expect("audio:song", &["song.mp3"]);
    expect("audio:clip", &[]);
    expect("!doc: !audio: !video: !image: !exe: !zip: file:", &[]);
}

#[test]
fn precedence_and_reorder() {
    // SYN-009, MOD-035: OR first by default.
    expect("report txt|mkv", &["report.txt"]);
    expect(
        "?and-precedence: report txt|mkv",
        &["report.txt", "clip.mkv"],
    );
    expect(
        "report txt|mkv ?and-precedence:",
        &["report.txt", "clip.mkv"],
    );
    expect(
        "?and-precedence: ?or-precedence: report txt|mkv",
        &["report.txt"],
    );
    let and_first = SearchOptions {
        precedence: Precedence::AndFirst,
        ..SearchOptions::default()
    };
    expect_with("report txt|mkv", &and_first, &["report.txt", "clip.mkv"]);
    expect_with(
        "?or-precedence: report txt|mkv",
        &and_first,
        &["report.txt"],
    );
    expect_with(
        "?no-and-precedence: report txt|mkv",
        &and_first,
        &["report.txt"],
    );
    // SYN-011, MOD-036: the same results either way.
    for q in [
        "*.txt report",
        "audio:|report !pdf",
        "<rep|song> nopunc:port",
    ] {
        let plain = run_with(q, &SearchOptions::default());
        assert_eq!(
            run_with(&format!("?no-reorder: {q}"), &SearchOptions::default()),
            plain
        );
    }
}

#[test]
fn accepted_modifiers() {
    // MOD-027, MOD-039: accepted, no effect on names.
    let want = run_with("report", &SearchOptions::default());
    for m in [
        "ascii:",
        "noascii:",
        "utf8:",
        "global:",
        "no-fast-regex:",
        "fast-regex:",
    ] {
        assert_eq!(
            run_with(&format!("{m}report"), &SearchOptions::default()),
            want,
            "{m}"
        );
    }
    expect(
        "regex:dotall:multiline:ungreedy:^re.*t$",
        &["re-port.txt", "report.txt"],
    );
}

fn spec(text: &str) -> parse::TextSpec {
    parse::TextSpec {
        text: text.into(),
        regex: true,
        ..parse::TextSpec::default()
    }
}

#[test]
fn regex_flags() {
    // RX-007
    let hay = b"ab\ncd";
    let re = |s: parse::TextSpec| plan::compile_regex(&s).expect("valid");
    assert!(!re(spec("b.c")).is_match(hay));
    assert!(
        re(parse::TextSpec {
            dot_all: true,
            ..spec("b.c")
        })
        .is_match(hay)
    );
    assert!(!re(spec("^cd")).is_match(hay));
    assert!(
        re(parse::TextSpec {
            multi_line: true,
            ..spec("^cd")
        })
        .is_match(hay)
    );
    let found = |s: parse::TextSpec| re(s).find(b"report.txt").map(|m| m.range());
    assert_eq!(found(spec("r.*t")), Some(0..10));
    assert_eq!(
        found(parse::TextSpec {
            ungreedy: true,
            ..spec("r.*t")
        }),
        Some(0..6)
    );
    // Through the parser.
    let q = Query::parse(
        "regex:dot-all:multi-line:ungreedy:x",
        &SearchOptions::default(),
    );
    match q.node() {
        parse::Node::Text(s) => assert!(s.dot_all && s.multi_line && s.ungreedy),
        n => panic!("{n:?}"),
    }
}

fn hl(query: &str, name: &str) -> Vec<Range16> {
    Highlighter::new(&Query::parse(query, &SearchOptions::default()))
        .highlight(name, "C:\\Docs")
        .0
}

#[test]
fn highlighting() {
    // MOD-030 / HL-003
    assert_eq!(hl("no-highlight:rep", "report.txt"), Vec::<Range16>::new());
    assert_eq!(hl("no-highlight:rep port", "report.txt"), [[2, 6]]);
    assert_eq!(
        hl("?no-highlight: rep", "report.txt"),
        Vec::<Range16>::new()
    );
    // Ignored characters inside a match are marked, not those after it.
    assert_eq!(hl("nopunc:report", "re-port.txt"), [[0, 7]]);
    assert_eq!(hl("nopunc:port.", "re-port."), [[3, 7]]);
    assert_eq!(hl("prefix:port", "report re-port"), [[10, 14]]);
    assert_eq!(hl("suffix:re", "report re-port"), [[7, 9]]);
    assert_eq!(hl("regex:ungreedy:r.*t", "report.txt"), [[0, 6]]);
    assert_eq!(hl("a&ast:b", "a*b.txt"), [[0, 3]]);
}
