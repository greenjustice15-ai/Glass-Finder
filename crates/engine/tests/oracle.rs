//! The engine against Everything (M3.2): every query of the oracle corpus,
//! run on the oracle tree, must find what the reference copy of Everything
//! found (`crates/testkit/oracle/golden.txt`, written by the `oracle`
//! example). A difference must be listed in
//! `crates/testkit/oracle/differences.txt` with its reason: a PARITY
//! decision, `BUG`, or `OPEN-<topic>` while it has not been worked through.
//!
//! Without a golden file the test has nothing to compare and passes. The
//! results are compared as sets; Everything's order is kept in the golden
//! file for the sort decisions (D-018, D-038).

use gf_engine::efu::{EfuReadOptions, read_efu};
use gf_engine::index::store::ColumnConfig;
use gf_engine::query::{CancelToken, DateContext, Query, SearchOptions};
use gf_testkit::oracle::corpus::{Flags, Query as CorpusQuery};
use gf_testkit::oracle::golden::Golden;
use gf_testkit::oracle::tree::OracleTree;
use std::collections::{BTreeSet, HashMap};
use std::fmt::Write as _;
use std::path::Path;

fn oracle_dir() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../testkit/oracle")
}

/// `crates/testkit/oracle/differences.txt`: `<reason> <corpus line>` per
/// line, the reason a PARITY decision (`D-023`) or `BUG`.
fn known_differences() -> HashMap<String, String> {
    let text = std::fs::read_to_string(oracle_dir().join("differences.txt")).unwrap_or_default();
    text.lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .filter_map(|l| l.split_once(' '))
        .map(|(reason, line)| (line.to_owned(), reason.to_owned()))
        .collect()
}

/// The engine's options for a corpus line; Everything's regex toggle
/// becomes `regex*:` (the rest of the text is one regex, SYN-016).
fn engine_query(q: &CorpusQuery) -> (String, SearchOptions) {
    let Flags {
        case,
        whole_word,
        path,
        diacritics,
        regex,
        prefix,
        suffix,
        ignore_punctuation,
        ignore_whitespace,
    } = q.flags;
    let options = SearchOptions {
        match_case: case,
        match_whole_word: whole_word,
        match_path: path,
        match_diacritics: diacritics,
        match_prefix: prefix,
        match_suffix: suffix,
        ignore_punctuation,
        ignore_whitespace,
        ..SearchOptions::default()
    };
    let text = if regex {
        format!("regex*:{}", q.text)
    } else {
        q.text.clone()
    };
    (text, options)
}

#[test]
fn engine_matches_everything() {
    let Ok(text) = std::fs::read_to_string(oracle_dir().join("golden.txt")) else {
        eprintln!("no golden file yet: run the oracle example (M3.2)");
        return;
    };
    let golden = Golden::parse(&text).expect("golden file");
    let tree = OracleTree::build();
    assert_eq!(
        (golden.header.tree_hash, golden.header.rows),
        (tree.hash(), tree.paths.len()),
        "the golden file is for another oracle tree: run the oracle example again"
    );
    let options = EfuReadOptions {
        columns: ColumnConfig::ALL,
        base_dir: None,
    };
    let (store, report) = read_efu(&tree.efu, &options).expect("oracle tree");
    assert_eq!(report.skipped_rows, 0, "{:?}", report.first_skipped);
    let rows = tree.rows_by_path();
    let row_of: HashMap<u32, u32> = store
        .iter()
        .filter_map(|id| {
            let path = store.full_path(id).to_ascii_lowercase();
            rows.get(&path).map(|&r| (id.as_u32(), r as u32))
        })
        .collect();
    assert_eq!(row_of.len(), tree.paths.len(), "every row is an entry");
    let dates = DateContext::in_zone(golden.header.now, &golden.header.zone)
        .unwrap_or_else(|| DateContext::fixed(golden.header.now, 0));
    let known = known_differences();
    let name = |row: u32| tree.paths[row as usize].clone();

    let mut unexplained = Vec::new();
    let mut explained = 0;
    let mut refused = 0;
    let mut fixed = Vec::new();
    let mut out = String::new();
    for e in &golden.entries {
        let Ok(want) = &e.rows else {
            refused += 1;
            continue;
        };
        let (text, options) = engine_query(&e.query);
        let got: BTreeSet<u32> = Query::parse_at(&text, &options, &dates)
            .search(&store, &CancelToken::never())
            .expect("not cancelled")
            .to_ids()
            .iter()
            .filter_map(|id| row_of.get(id).copied())
            .collect();
        let want: BTreeSet<u32> = want.iter().copied().collect();
        if got == want {
            if known.contains_key(&e.query.line()) {
                fixed.push(e.query.line());
            }
            continue;
        }
        let line = e.query.line();
        let missing: Vec<u32> = want.difference(&got).copied().collect();
        let extra: Vec<u32> = got.difference(&want).copied().collect();
        let reason = known.get(&line);
        let _ = writeln!(
            out,
            "{} {line:?}: Everything {}, engine {}; missing {} (e.g. {:?}), extra {} (e.g. {:?})",
            reason.map_or("NEW", String::as_str),
            want.len(),
            got.len(),
            missing.len(),
            missing.iter().take(3).map(|&r| name(r)).collect::<Vec<_>>(),
            extra.len(),
            extra.iter().take(3).map(|&r| name(r)).collect::<Vec<_>>(),
        );
        if reason.is_some() {
            explained += 1;
        } else {
            unexplained.push(line);
        }
    }
    // The full list, for working through the differences.
    let report = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/oracle/report.txt");
    if let Some(dir) = report.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(&report, &out);
    eprintln!(
        "{} queries; {} differ, {explained} of them recorded; {refused} refused by Everything; report in {}",
        golden.entries.len(),
        unexplained.len() + explained,
        report.display()
    );
    let stale: Vec<&String> = known
        .keys()
        .filter(|k| !golden.entries.iter().any(|e| &e.query.line() == *k))
        .collect();
    assert!(
        stale.is_empty(),
        "differences.txt names queries not in the golden file: {stale:?}"
    );
    assert!(
        fixed.is_empty(),
        "these queries now match Everything: remove them from differences.txt: {fixed:?}"
    );
    assert!(
        unexplained.is_empty(),
        "{} queries differ from Everything without a recorded reason:\n{out}",
        unexplained.len()
    );
}

/// Without a golden file too: every corpus line parses and searches the
/// probes after a small synthetic tree, and the plan agrees with the naive
/// evaluator (the full tree takes minutes in a debug build).
#[test]
fn corpus_runs_on_the_oracle_tree() {
    use gf_engine::query::naive;
    let corpus =
        gf_testkit::oracle::corpus::parse(gf_testkit::oracle::corpus::CORPUS).expect("corpus");
    let tree = OracleTree::with_spec(&gf_testkit::synth::SynthSpec::new(400));
    let options = EfuReadOptions {
        columns: ColumnConfig::ALL,
        base_dir: None,
    };
    let (store, _) = read_efu(&tree.efu, &options).expect("oracle tree");
    let dates = DateContext::fixed(134_000_000_000_000_000, 0);
    for q in &corpus {
        let (text, options) = engine_query(q);
        let fast = Query::parse_at(&text, &options, &dates)
            .search(&store, &CancelToken::never())
            .expect("not cancelled")
            .to_ids();
        let slow = naive::evaluate_at(&store, &text, &options, &dates);
        assert_eq!(fast, slow, "optimised vs naive for {:?}", q.line());
    }
}

/// D-018: the name order of the whole oracle tree (the empty search, sorted
/// by name) is Everything's, entry for entry.
#[test]
fn name_order_matches_everything() {
    use gf_engine::results::{SortColumn, SortIndex};
    let Ok(text) = std::fs::read_to_string(oracle_dir().join("golden.txt")) else {
        return;
    };
    let golden = Golden::parse(&text).expect("golden file");
    let tree = OracleTree::build();
    let options = EfuReadOptions {
        columns: ColumnConfig::ALL,
        base_dir: None,
    };
    let (store, _) = read_efu(&tree.efu, &options).expect("oracle tree");
    let rows = tree.rows_by_path();
    let everything = golden
        .entries
        .iter()
        .find(|e| e.query.text.is_empty() && e.query.flags == Flags::default())
        .and_then(|e| e.rows.clone().ok())
        .expect("the empty search");
    let engine: Vec<u32> = SortIndex::build(&store)
        .all(&store, SortColumn::Name)
        .into_iter()
        .map(|id| {
            let path = store.full_path(gf_engine::index::store::EntryId::new(id));
            rows[&path.to_ascii_lowercase()] as u32
        })
        .collect();
    let first = everything.iter().zip(&engine).position(|(a, b)| a != b);
    if let Some(i) = first {
        panic!(
            "name order differs at position {i}: Everything {:?}, engine {:?}",
            tree.paths[everything[i] as usize], tree.paths[engine[i] as usize]
        );
    }
    assert_eq!(everything.len(), engine.len());
}
