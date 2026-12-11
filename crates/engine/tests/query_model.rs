//! Query model test: random v1 queries over small synthetic trees, with random
//! edits that break the name and parent orders, must give the same results
//! through the optimised evaluator as through the naive reference evaluator,
//! also when a search refines the previous one. A second property checks that
//! arbitrary text never makes the parser or the evaluator panic.

use gf_engine::index::store::{
    BuildEntry, ColumnConfig, EntryId, Kind, Meta, MftFields, Name, Store, StoreBuilder,
    UNKNOWN_U64,
};
use gf_engine::query::{
    CancelToken, DateOrder, Precedence, Query, SearchOptions, SearchOutcome, Searcher, naive,
};
use gf_testkit::synth::SynthSpec;
use proptest::prelude::*;

fn build(entries: usize, seed: u64) -> Store {
    let tree = SynthSpec {
        seed,
        ..SynthSpec::new(entries)
    }
    .generate()
    .expect("spec");
    let mut b = StoreBuilder::with_capacity(ColumnConfig::ALL, tree.len());
    for e in tree.iter() {
        let mft = MftFields {
            record: e.key as u32,
            sequence: (e.key % 7) as u16,
            hard_link_secondary: false,
        };
        b.add_mft(
            BuildEntry {
                key: e.key,
                parent: e.parent,
                name: Name::new(e.name).expect("valid"),
                kind: if e.is_folder {
                    Kind::Folder
                } else {
                    Kind::File
                },
                meta: Meta {
                    size: e.size.unwrap_or(UNKNOWN_U64),
                    date_modified: e.date_modified,
                    date_created: e.date_created,
                    date_accessed: UNKNOWN_U64,
                    attributes: e.attributes,
                },
                reconstructed: false,
            },
            mft,
        )
        .expect("fits");
    }
    b.build().0
}

/// Words that occur in synthetic names, plus non-ASCII and edge cases.
const WORDS: &[&str] = &[
    "report", "rep", "data", "test", "src", "docs", "index", "e", "a", "1", "2023", ".js", "txt",
    "café", "cafe", "résumé", "RESUME", "naïve", "é", "日本", "ß", "Ærø", "copy", "new", "build",
    "config", "main", "_", "-", " ", "x", "Users", "AppData", "readme",
];

const WILDCARDS: &[&str] = &[
    "*.txt",
    "*.js",
    "rep*",
    "*a?e*",
    "?",
    "*",
    "**",
    "d*a",
    "*.?s",
    "*test*",
    "??*.md",
    "**\\src\\*",
    "c:\\**.txt",
    "*\\docs\\*",
    "*.*",
    // M3.1d: the extended set (only with `wildcards:`), star-all, entities.
    "wildcards:*#*",
    "wildcards:[a-m]*",
    "wildcards:*[!aeiou].?s",
    "wildcards:[[]*",
    "wildcards:\\[s]rc\\*",
    "wildcards:d[!\\]*",
    "star-all:c:\\*.txt",
    "star-all:*src*",
    "a&ast:*",
    "*&quest:*",
    "&#x2a:",
    "rep&sp:",
    "x&vert:y",
    "&#46:js",
];

const PATHS: &[&str] = &[
    "\\src",
    "\\docs\\",
    "src\\",
    "c:",
    "d:",
    "\\test\\da",
    "\\users\\",
    "\\src\\main",
    "c:\\program files\\",
    "\\",
    "\\\\",
    "a\\b\\c\\d\\e\\f\\g\\h",
    "\\new folder",
];

const REGEXES: &[&str] = &[
    "^rep", "\\d+$", "a|b", "[ae]{2}", "(?i)TEST", "^.$", "x(", "\\\\src",
];

/// Function terms with values that do not depend on the clock (synthetic
/// dates lie in 2004 to 2025).
const FUNCTIONS: &[&str] = &[
    "size:>1mb",
    "size:<=1kb",
    "size:10kb",
    "size:=0",
    "size:empty",
    "size:tiny;huge",
    "size:1kb..1mb",
    "size:!10kb",
    "size:unknown",
    "size:",
    "size:abc",
    "dm:2020",
    "dm:>2024-06",
    "dm:<=2010",
    "dm:2015..2016-03",
    "dm:2019-2020",
    "dm:unknown",
    "dc:<2012",
    "dc:2020-05-01..2021",
    "da:unknown",
    "attrib:H",
    "attrib:hs",
    "attrib:D",
    "attrib:!A",
    "attrib:0x2;0x4",
    "attrib:",
    "ext:js",
    "ext:txt;md;.json",
    "ext:*.j*",
    "ext:?s",
    "ext:",
    "extension:md",
    "ext:JS",
    "name:report",
    "name:",
    "stem:rep*",
    "stem:",
    "full-path:src",
    "loc:src",
    "location:docs",
    "parent:c:\\users",
    "parent-name:src",
    "parent-name:docs",
    "ancestor:c:\\",
    "ancestor-name:src",
    "root:",
    "child:*.js",
    "child-file:readme*",
    "child-folder:src",
    "descendant:*.txt",
    "descendant-folder:docs",
    "sibling:*.js",
    "sibling-file:index*",
    "sibling-folder:src",
    "empty:",
    "len:<5",
    "namelen:5..10",
    "fullpathlen:>40",
    "depth:3",
    "parents:<=1",
    "child-count:0",
    "childcount:>5",
    "child-file-count:2",
    "child-folder-count:>=1",
    "descendant-count:>100",
    "descendant-file-count:1..10",
    "descendant-folder-count:0",
    "child-count:unknown",
    "file-id:<100",
    "frn:0x10",
    "parent-file-id:5",
    "parentfrn:>1000",
    "depth:abc",
    "dmyear:2010..2015",
    "dmmonth:dec;jan",
    "dmday:1st",
    "dmdow:saturday;sunday",
    "dmhour:>=18",
    "dmtime:9am..5pm",
    "dmdate:2020-02-29",
    "dcyear:<2008",
    "dcdow:3",
    "datime:unknown",
    "dm:*-06-*",
    "dm:2015-*-01",
    "dm:*-*-*T00",
    "dc:*-12-25;2020",
    "dm:>*-1",
    "metric:size:1mb",
    "metric:size:<10kb",
    "dmmonth:abc",
    "dm:1/2/2015",
    "dm:3.4.10..5/2020",
    "audio:",
    "doc:",
    "image:|video:",
    "exe:",
    "zip:rep",
    "doc:report",
    "ext:&ast:",
    // M3.1e: catalog properties, computed and not gathered (D-046).
    "width:>100",
    "width:unknown",
    "length:unknown;>3m",
    "size-on-disk:>1kb",
    "title:report",
    "sibling-count:<3",
    "sibling-file-count:1..4",
    "sibling-folder-count:0",
    "name-length-in-utf-8-bytes:>8",
    "path-and-name-length-in-utf-8-bytes:<25",
    "long-name:rep",
    "parent-path:src",
    "sibling:$stem:.txt",
    "sibling-file:$stem:.*",
    "sibling-folder:$name:*",
    "sibling:$stem:",
    "case:sibling:$name-length:*",
];

const MODIFIERS: &[&str] = &[
    "case:",
    "nocase:",
    "ww:",
    "path:",
    "nopath:",
    "file:",
    "folder:",
    "whole:",
    "startwith:",
    "endwith:",
    "diacritics:",
    "no-diacritics:",
    "no-wildcards:",
    "^:",
    "$:",
    "\\:",
    "prefix:",
    "suffix:",
    "no-prefix:",
    "nopunc:",
    "nows:",
    "star-all:",
    "wildcards:",
    "no-highlight:",
    "and-precedence:",
    "or-precedence:",
    "no-reorder:",
    "utf8:",
    "dotall:",
    "ungreedy:",
];

fn pick(list: &'static [&'static str]) -> impl Strategy<Value = String> {
    proptest::sample::select(list).prop_map(str::to_owned)
}

fn quote(s: String) -> String {
    if s.contains([' ', '|', '<', '>', '!', '"']) || s.is_empty() {
        format!("\"{}\"", s.replace('"', ""))
    } else {
        s
    }
}

fn term() -> impl Strategy<Value = String> {
    let text = prop_oneof![
        4 => pick(WORDS).prop_map(quote),
        2 => pick(WILDCARDS),
        2 => pick(PATHS).prop_map(quote),
        1 => pick(REGEXES).prop_map(|r| format!("regex:{}", quote(r))),
        2 => pick(FUNCTIONS),
    ];
    (
        proptest::collection::vec(pick(MODIFIERS), 0..2),
        text,
        any::<bool>(),
    )
        .prop_map(|(mods, text, global)| {
            let mut s = String::new();
            if global && !mods.is_empty() {
                s.push('?');
            }
            s.push_str(&mods.concat());
            s.push_str(&text);
            s
        })
}

fn query() -> impl Strategy<Value = String> {
    term().prop_recursive(3, 12, 3, |inner| {
        prop_oneof![
            proptest::collection::vec(inner.clone(), 1..4).prop_map(|v| v.join(" ")),
            proptest::collection::vec(inner.clone(), 2..4).prop_map(|v| v.join(" | ")),
            inner.clone().prop_map(|q| format!("!{q}")),
            (proptest::collection::vec(pick(MODIFIERS), 0..2), inner)
                .prop_map(|(m, q)| format!("{}<{q}>", m.concat())),
        ]
    })
}

fn options() -> impl Strategy<Value = SearchOptions> {
    (
        any::<[bool; 7]>(),
        any::<[bool; 4]>(),
        any::<bool>(),
        0u8..7,
        0u8..3,
    )
        .prop_map(|(b, w, and_first, day, order)| SearchOptions {
            match_prefix: w[0],
            match_suffix: w[1],
            ignore_punctuation: w[2] && w[3],
            ignore_whitespace: w[3] && !w[0],
            // The global regex toggle (RX-002), one case in eight.
            regex: b[0] && b[1] && b[2],
            match_case: b[0],
            match_whole_word: b[1],
            match_path: b[2],
            match_diacritics: b[3],
            wildcards: b[4] || b[6],
            match_whole_filename_with_wildcards: b[5] || b[6],
            precedence: if and_first {
                Precedence::AndFirst
            } else {
                Precedence::OrFirst
            },
            allow_literal_operators: b[6],
            first_day_of_week: day,
            date_order: match order {
                0 => DateOrder::DayMonthYear,
                1 => DateOrder::MonthDayYear,
                _ => DateOrder::YearMonthDay,
            },
        })
}

#[derive(Clone, Debug)]
enum Edit {
    Rename(usize, usize),
    Move(usize, usize),
    Delete(usize),
    Insert(usize, usize),
}

fn edit() -> impl Strategy<Value = Edit> {
    prop_oneof![
        (any::<usize>(), any::<usize>()).prop_map(|(a, b)| Edit::Rename(a, b)),
        (any::<usize>(), any::<usize>()).prop_map(|(a, b)| Edit::Move(a, b)),
        any::<usize>().prop_map(Edit::Delete),
        (any::<usize>(), any::<usize>()).prop_map(|(a, b)| Edit::Insert(a, b)),
    ]
}

const NEW_NAMES: &[&str] = &[
    r"src\main",
    r"a\b.txt",
    "report final.txt",
    "Café",
    "src",
    "docs",
    "data_2023.csv",
    "x",
    "Résumé.pdf",
    "日本.txt",
    "test",
    "index.js",
];

fn apply(store: &mut Store, e: &Edit) {
    let live: Vec<EntryId> = store.iter().collect();
    let folders: Vec<EntryId> = live
        .iter()
        .copied()
        .filter(|&i| store.is_folder(i))
        .collect();
    if live.is_empty() || folders.is_empty() {
        return;
    }
    let name = |i: usize| Name::new(NEW_NAMES[i % NEW_NAMES.len()]).expect("name");
    // Refused edits (cycles, roots, non-empty folders) change nothing.
    let _ = match *e {
        Edit::Rename(a, n) => store.rename(live[a % live.len()], name(n)),
        Edit::Move(a, f) => store.move_entry(live[a % live.len()], folders[f % folders.len()]),
        Edit::Delete(a) => store.delete(live[a % live.len()]),
        Edit::Insert(f, n) => store
            .insert(
                folders[f % folders.len()],
                name(n),
                if n % 3 == 0 { Kind::Folder } else { Kind::File },
                &Meta::UNKNOWN,
            )
            .map(|_| ()),
    };
}

/// Arbitrary Unicode, operator soup, and modifier chains.
fn any_text() -> impl Strategy<Value = String> {
    let soup = proptest::collection::vec(
        proptest::sample::select(
            &[
                ' ', 'a', 'Z', '0', '<', '>', '|', '!', '"', '*', '?', ':', '\\', '^', '$', '#',
                '.', '-', 'é', '\u{301}', '&', '[', ']', ';', 's', 'p', 'x',
            ][..],
        ),
        0..40,
    )
    .prop_map(|v| v.into_iter().collect::<String>());
    prop_oneof![
        any::<String>(),
        soup,
        proptest::collection::vec(pick(MODIFIERS), 0..6).prop_map(|m| m.concat()),
    ]
}

fn check(store: &Store, text: &str, o: &SearchOptions) -> Result<(), TestCaseError> {
    let fast = Query::parse(text, o)
        .search(store, &CancelToken::never())
        .expect("not cancelled");
    let slow = naive::evaluate(store, text, o);
    prop_assert_eq!(fast.to_ids(), slow, "query {:?} options {:?}", text, o);
    Ok(())
}

proptest! {
    // 64 cases by default; `PROPTEST_CASES` overrides (for longer local runs).
    #![proptest_config(ProptestConfig::with_cases(
        std::env::var("PROPTEST_CASES").ok().and_then(|v| v.parse().ok()).unwrap_or(64)
    ))]

    #[test]
    fn optimised_equals_naive(
        entries in 50usize..600,
        seed in any::<u64>(),
        edits in proptest::collection::vec(edit(), 0..12),
        queries in proptest::collection::vec(query(), 1..6),
        o in options(),
    ) {
        let mut store = build(entries, seed);
        for e in &edits {
            apply(&mut store, e);
        }
        for q in &queries {
            check(&store, q, &o)?;
        }
    }

    #[test]
    fn refinement_equals_naive(
        entries in 50usize..600,
        seed in any::<u64>(),
        edits in proptest::collection::vec(edit(), 0..6),
        base in query(),
        extra in prop_oneof![pick(WORDS).prop_map(|w| format!(" {}", quote(w))), "[a-z]{1,2}", Just(String::new())],
        o in options(),
    ) {
        let mut store = build(entries, seed);
        for e in &edits {
            apply(&mut store, e);
        }
        let mut s = Searcher::new();
        let tok = CancelToken::never();
        let first = s.search(&store, Query::parse(&base, &o), &tok);
        let first_refined = matches!(first, SearchOutcome::Complete { refined: true, .. });
        prop_assert!(!first_refined, "a first search cannot refine");
        let next = format!("{base}{extra}");
        let second = s.search(&store, Query::parse(&next, &o), &tok);
        let SearchOutcome::Complete { results, .. } = second else {
            return Err(TestCaseError::fail("cancelled"));
        };
        prop_assert_eq!(results.to_ids(), naive::evaluate(&store, &next, &o), "{:?} -> {:?}", base, next);
    }

    #[test]
    fn parser_and_evaluator_never_panic(
        text in any_text(),
        o in options(),
    ) {
        let store = build(60, 7);
        let q = Query::parse(&text, &o);
        let r = q.search(&store, &CancelToken::never()).expect("not cancelled");
        prop_assert!(r.len() <= store.live_count());
    }
}

#[test]
fn refinement_actually_refines() {
    let store = build(2000, SynthSpec::DEFAULT_SEED);
    let o = SearchOptions::default();
    let mut s = Searcher::new();
    let tok = CancelToken::never();
    s.search(&store, Query::parse("rep", &o), &tok);
    let r = s.search(&store, Query::parse("repo", &o), &tok);
    assert!(matches!(r, SearchOutcome::Complete { refined: true, .. }));
}
