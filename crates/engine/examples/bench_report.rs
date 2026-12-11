//! M1.8 report: the numbers of `docs/BENCHMARKS.md` as Markdown tables.
//! Build rate, bytes per entry in memory and on disk, snapshot save and load,
//! the ten benchmark queries, refinement, sort switches and live changes
//! (the sort data's delta, M1.4), each timed repeatedly with p50, p95 and
//! p99, on the synthetic trees.
//!
//! ```text
//! cargo run --release -p gf-engine --example bench_report                 # 1M, 2M, 5M
//! cargo run --release -p gf-engine --example bench_report -- 2000000 --runs=200
//! ```
//!
//! The criterion suite (`cargo bench -p gf-engine`) measures the same
//! operations for run-to-run comparison.

use gf_engine::index::snapshot;
use gf_engine::index::store::{
    BuildEntry, ColumnConfig, EntryId, Kind, Meta, Name, Store, StoreBuilder, UNKNOWN_U64,
};
use gf_engine::query::ResultSet;
use gf_engine::query::{CancelToken, Query, SearchOptions, SearchOutcome, Searcher};
use gf_engine::results::{
    NoExtra, SortColumn, SortIndex, SortKey, SortSpec, SortedResults, delta_limit,
};
use gf_testkit::synth::{SynthSpec, SynthTree};
use std::hint::black_box;
use std::time::{Duration, Instant};

/// The ten benchmark queries (also in `benches/engine.rs`).
const QUERIES: &[(&str, &str)] = &[
    ("Short substring", "rep"),
    ("Long substring", "controller"),
    ("Multi-term AND", "report final pdf"),
    ("OR", "invoice|budget"),
    ("Negation", "photo !jpg"),
    ("Wildcard", "*.mp3"),
    ("Path term with `\\`", "\\src\\main"),
    ("`case:`", "case:Report"),
    ("`file:` + term", "file:config"),
    ("`size:`", "size:>1mb"),
    ("`dm:` range", "dm:2020..2021-06"),
    ("`ext:` list", "ext:jpg;png;gif"),
    ("`ext:` + `size:` + term", "ext:pdf size:>100kb report"),
    ("`stem:`", "stem:report"),
    ("`parent:` path", "parent:c:\\users"),
    ("`child:` name", "child:*.mp3"),
    ("`descendant-count:`", "descendant-count:>1000"),
    ("`depth:` + term", "depth:4 report"),
    ("`dmyear:`", "dmyear:2015..2018"),
    (
        "`dmdow:` + `dmtime:`",
        "dmdow:saturday;sunday dmtime:9pm..11pm",
    ),
    ("Wildcard date", "dm:*-12-25"),
    ("`dmyear:` + term", "dmyear:2020 report"),
    ("`regex:`", "regex:^report.*\\.pdf$"),
    ("`prefix:`", "prefix:rep"),
    ("`nopunc:`", "nopunc:reportfinal"),
    ("Extended wildcards", "wildcards:*[0-9]#.mp3"),
    ("Entity", "report&sp:final"),
    ("`audio:` macro", "audio:"),
    ("`?no-reorder:`", "?no-reorder: report final pdf"),
    ("Property not gathered", "width:>1000"),
    ("`sibling-count:`", "sibling-count:<3"),
    (
        "UTF-8 path length",
        "path-and-name-length-in-utf-8-bytes:>100",
    ),
    ("`sibling:$stem:`", "ext:jpg sibling:$stem:.raw"),
    ("`sibling:$stem:` wildcards", "sibling:$stem:.*"),
];

const COLUMNS: &[(&str, SortColumn)] = &[
    ("Name", SortColumn::Name),
    ("Path", SortColumn::Path),
    ("Size", SortColumn::Size),
    ("Date modified", SortColumn::DateModified),
];

/// Live changes: a copy of the store with change tracking, changed until the
/// change log holds 1 000 entries and then the rebase limit; for each, the
/// delta update, the sorts with that delta, and the rebase.
fn live_changes(store: &Store, sort: &SortIndex, runs: usize) {
    let limit = delta_limit(store.len());
    println!(
        "
| Live changes (delta) | {} changed entries | {} changed entries (the rebase limit) |
|---|---|---|",
        count(1000),
        count(limit)
    );
    let files: Vec<EntryId> = store.iter().filter(|&e| !store.is_folder(e)).collect();
    let folders: Vec<EntryId> = store.iter().filter(|&e| store.is_folder(e)).collect();
    let mut rows: Vec<[String; 2]> = vec![Default::default(); 6];
    let mut live = store.clone();
    live.track_changes();
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for (slot, target) in [1000, limit].into_iter().enumerate() {
        // Mostly new sizes (each also changes the folder sizes above), some
        // new files.
        let mut i = 0u64;
        while live.changes().map_or(0, |c| c.count()) < target {
            let r = next();
            if r % 4 == 0 {
                let parent = folders[(r / 4) as usize % folders.len()];
                let name = format!("new-{i}.txt");
                live.insert(
                    parent,
                    Name::new(&name).expect("valid"),
                    Kind::File,
                    &Meta {
                        size: r % 100_000,
                        ..Meta::UNKNOWN
                    },
                )
                .expect("insert");
            } else {
                let f = files[(r / 4) as usize % files.len()];
                live.set_size(f, r % 1_000_000).expect("size");
            }
            i += 1;
        }
        let mut updated = None;
        let update = time(runs.min(20), || {
            updated = Some(sort.updated(&live).expect("a delta"));
        });
        let updated = updated.expect("timed");
        let rep_now = Query::parse("rep", &SearchOptions::default())
            .search(&live, &CancelToken::never())
            .expect("complete");
        let by_name = time(runs.min(50), || {
            black_box(SortedResults::everything(&live, &updated, SortColumn::Name, false).len());
        });
        let by_size = time(runs.min(50), || {
            black_box(SortedResults::everything(&live, &updated, SortColumn::Size, false).len());
        });
        let rep_size = time(runs, || {
            black_box(SortedResults::new(&live, &updated, &rep_now, SortColumn::Size, false).len());
        });
        let rebase = time(runs.min(10), || {
            black_box(updated.rebased(&live));
        });
        rows[0][slot] = fmt3(update);
        rows[1][slot] = fmt3(by_name);
        rows[2][slot] = fmt3(by_size);
        rows[3][slot] = format!("{} ({} results)", fmt3(rep_size), count(rep_now.len()));
        rows[4][slot] = fmt3(rebase);
        rows[5][slot] = format!(
            "{:.1} MB",
            (updated.heap_bytes() - sort.heap_bytes()) as f64 / 1e6
        );
    }
    let labels = [
        "Delta update (sorts the changed entries)",
        "Everything by name, with the delta",
        "Everything by size, with the delta",
        "`rep` by size, with the delta",
        "Rebase (delta merged into new sort data)",
        "Delta memory",
    ];
    for (label, [a, b]) in labels.iter().zip(rows) {
        println!("| {label} | {a} | {b} |");
    }
}

fn build(tree: &SynthTree) -> Store {
    let mut b = StoreBuilder::with_capacity(ColumnConfig::DEFAULT, tree.len());
    for e in tree.iter() {
        b.add(BuildEntry {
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
        })
        .expect("fits");
    }
    b.build().0
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// p50, p95, p99 in milliseconds (nearest rank).
fn percentiles(mut v: Vec<Duration>) -> [f64; 3] {
    v.sort();
    let at = |p: f64| ms(v[((v.len() as f64 * p).ceil() as usize).clamp(1, v.len()) - 1]);
    [at(0.50), at(0.95), at(0.99)]
}

/// Runs `f` three times to warm up, then `runs` times timed.
fn time(runs: usize, mut f: impl FnMut()) -> [f64; 3] {
    for _ in 0..3 {
        f();
    }
    percentiles(
        (0..runs)
            .map(|_| {
                let t = Instant::now();
                f();
                t.elapsed()
            })
            .collect(),
    )
}

fn fmt3(p: [f64; 3]) -> String {
    format!("{:.1} / {:.1} / {:.1} ms", p[0], p[1], p[2])
}

fn count(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push('\u{202f}');
        }
        out.push(c);
    }
    out
}

fn main() {
    let mut sizes: Vec<usize> = Vec::new();
    let mut runs = 100;
    for a in std::env::args().skip(1) {
        if let Some(v) = a.strip_prefix("--runs=") {
            runs = v.parse().expect("--runs=<number>");
        } else {
            sizes.push(a.parse().expect("an entry count or --runs=<number>"));
        }
    }
    if sizes.is_empty() {
        sizes = vec![1_000_000, 2_000_000, 5_000_000];
    }
    println!(
        "Release build, {} threads, {runs} timed runs per row after 3 warm-up runs; p50 / p95 / p99.",
        std::thread::available_parallelism().map_or(1, |n| n.get())
    );
    let dir = std::env::temp_dir().join(format!("gf-bench-report-{}", std::process::id()));
    let path = dir.join(snapshot::FILE_NAME);
    let options = SearchOptions::default();
    let token = CancelToken::never();

    for entries in sizes {
        let t = Instant::now();
        let tree = SynthSpec::new(entries).generate().expect("spec");
        let generated = t.elapsed();
        let t = Instant::now();
        let store = build(&tree);
        let built = t.elapsed();
        drop(tree);
        let t = Instant::now();
        let sort = SortIndex::build(&store);
        let sorted = t.elapsed();
        let n = store.live_count();

        let mem = store.heap_bytes().total();
        let sort_mem = sort.heap_bytes();
        let saves: Vec<Duration> = (0..3)
            .map(|_| {
                let t = Instant::now();
                snapshot::save(&path, &store, Some(&sort), &[]).expect("save");
                t.elapsed()
            })
            .collect();
        let file = std::fs::metadata(&path).expect("snapshot").len();
        let loads = time(5, || {
            black_box(snapshot::load(&path).expect("load"));
        });
        let per = |b: u64| b as f64 / n as f64;

        println!("\n### {} entries\n", count(n));
        println!("| Measure | Result |\n|---|---|");
        println!(
            "| Synthetic tree generated | {:.2} s |",
            generated.as_secs_f64()
        );
        println!(
            "| Store built | {:.2} s, {:.2} million entries per second |",
            built.as_secs_f64(),
            n as f64 / built.as_secs_f64() / 1e6
        );
        println!("| Sort data built | {:.0} ms |", ms(sorted));
        println!(
            "| Memory | store {:.1} MB ({:.1} bytes per entry) + sort data {:.1} MB ({:.1}) = {:.1} bytes per entry |",
            mem as f64 / 1e6,
            per(mem as u64),
            sort_mem as f64 / 1e6,
            per(sort_mem as u64),
            per((mem + sort_mem) as u64)
        );
        println!(
            "| Snapshot file | {:.1} MB, {:.1} bytes per entry |",
            file as f64 / 1e6,
            per(file)
        );
        println!(
            "| Snapshot save (with flush) | {:.0} ms (3 runs, median) |",
            percentiles(saves)[0]
        );
        println!(
            "| Snapshot load (file in the Windows cache, all checks) | {} |",
            fmt3(loads)
        );

        println!("\n| Query | Text | Results | p50 / p95 / p99 |\n|---|---|---|---|");
        for (label, text) in QUERIES {
            let mut results = 0;
            let p = time(runs, || {
                // Parse and plan are part of a keystroke's cost.
                let q = Query::parse(text, &options);
                results = q.search(&store, &token).expect("complete").len();
            });
            let shown = text.replace('|', "\\|");
            println!("| {label} | `{shown}` | {} | {} |", count(results), fmt3(p));
        }
        let mut refine = Vec::with_capacity(runs);
        for _ in 0..runs {
            let mut s = Searcher::new();
            s.search(&store, Query::parse("repo", &options), &token);
            let t = Instant::now();
            let r = s.search(&store, Query::parse("repor", &options), &token);
            refine.push(t.elapsed());
            assert!(matches!(r, SearchOutcome::Complete { refined: true, .. }));
        }
        println!(
            "| Refinement | `repo` → `repor` | | {} |",
            fmt3(percentiles(refine))
        );

        let rep = Query::parse("rep", &options)
            .search(&store, &token)
            .expect("complete");
        println!(
            "\n| Sort switch to | Everything ({} results) | `rep` ({} results) |\n|---|---|---|",
            count(n),
            count(rep.len())
        );
        for (label, column) in COLUMNS {
            let all = time(runs.min(50), || {
                black_box(SortedResults::everything(&store, &sort, *column, false).len());
            });
            let some = time(runs, || {
                black_box(SortedResults::new(&store, &sort, &rep, *column, false).len());
            });
            println!("| {label} | {} | {} |", fmt3(all), fmt3(some));
        }
        // Sorts without a saved order (M3.4): ids sorted by their values.
        let specs: [(&str, SortSpec); 3] = [
            (
                "Extension, then size (M3.4)",
                SortSpec::column(SortKey::Property(gf_engine::props::ids::EXTENSION), false)
                    .then(SortColumn::Size, true),
            ),
            (
                "Size, then path (M3.4)",
                SortSpec::column(SortColumn::Size, false).then(SortColumn::Path, false),
            ),
            (
                "Name, folders mixed (M3.4)",
                SortSpec {
                    keys: vec![(SortColumn::Name.into(), false)],
                    mix: true,
                },
            ),
        ];
        for (label, spec) in &specs {
            let sorted = |r: Option<&ResultSet>| {
                SortedResults::with_spec(&store, &sort, r, spec, &NoExtra, &token)
                    .expect("complete")
                    .len()
            };
            let all = time(runs.min(10), || {
                black_box(sorted(None));
            });
            let some = time(runs, || {
                black_box(sorted(Some(&rep)));
            });
            println!("| {label} | {} | {} |", fmt3(all), fmt3(some));
        }

        live_changes(&store, &sort, runs);
    }
    let _ = std::fs::remove_dir_all(&dir);
}
