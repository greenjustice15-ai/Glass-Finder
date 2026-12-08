//! M1.3 measurements: query latency (p50, p95) of ten representative queries
//! on the synthetic trees, for both case-insensitive scan strategies.
//!
//! ```text
//! cargo run --release -p gf-engine --example query_measure            # 1M, 2M, 5M
//! cargo run --release -p gf-engine --example query_measure -- 2000000
//! ```

use gf_engine::index::store::{
    BuildEntry, ColumnConfig, Kind, Meta, Name, Store, StoreBuilder, UNKNOWN_U64,
};
use gf_engine::query::{
    CancelToken, Query, ScanStrategy, SearchOptions, SearchOutcome, Searcher, set_scan_strategy,
};
use gf_testkit::synth::SynthSpec;
use std::time::{Duration, Instant};

const QUERIES: &[(&str, &str)] = &[
    ("short substring", "rep"),
    ("long substring", "controller"),
    ("multi-term AND", "report final pdf"),
    ("OR", "invoice|budget"),
    ("negation", "photo !jpg"),
    ("wildcard", "*.mp3"),
    ("path term with \\", "\\src\\main"),
    ("case:", "case:Report"),
    ("file: + term", "file:config"),
    ("regex:", "regex:^report.*\\.pdf$"),
];

const RUNS: usize = 40;

fn build(entries: usize) -> Store {
    let tree = SynthSpec::new(entries).generate().expect("spec");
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

fn percentiles(mut v: Vec<Duration>) -> (f64, f64) {
    v.sort();
    let at = |p: f64| ms(v[((v.len() - 1) as f64 * p).round() as usize]);
    (at(0.50), at(0.95))
}

fn measure(store: &Store, text: &str) -> (f64, f64, usize) {
    let o = SearchOptions::default();
    let tok = CancelToken::never();
    let q = Query::parse(text, &o);
    let mut n = 0;
    for _ in 0..3 {
        n = q.search(store, &tok).expect("complete").len();
    }
    let times = (0..RUNS)
        .map(|_| {
            let t = Instant::now();
            // Parse and plan are part of a keystroke's cost.
            let q = Query::parse(text, &o);
            let r = q.search(store, &tok).expect("complete");
            std::hint::black_box(r.len());
            t.elapsed()
        })
        .collect();
    let (p50, p95) = percentiles(times);
    (p50, p95, n)
}

fn main() {
    let sizes: Vec<usize> = std::env::args()
        .skip(1)
        .filter_map(|a| a.parse().ok())
        .collect();
    let sizes = if sizes.is_empty() {
        vec![1_000_000, 2_000_000, 5_000_000]
    } else {
        sizes
    };
    println!(
        "threads: {}",
        std::thread::available_parallelism().map_or(1, |n| n.get())
    );
    for entries in sizes {
        let t = Instant::now();
        let store = build(entries);
        println!(
            "\n== {entries} entries (built in {:.0} ms)",
            ms(t.elapsed())
        );
        println!(
            "{:<20} {:<26} {:>9} {:>10} {:>10} {:>10} {:>10}",
            "query", "text", "results", "p50 fold", "p95 fold", "p50 pair", "p95 pair"
        );
        for (label, text) in QUERIES {
            set_scan_strategy(ScanStrategy::FoldThenMemmem);
            let (a50, a95, n) = measure(&store, text);
            set_scan_strategy(ScanStrategy::PackedPair);
            let (b50, b95, _) = measure(&store, text);
            println!(
                "{label:<20} {text:<26} {n:>9} {a50:>8.2}ms {a95:>8.2}ms {b50:>8.2}ms {b95:>8.2}ms"
            );
        }
        set_scan_strategy(ScanStrategy::PackedPair);
        // Refinement: typing one more character.
        let o = SearchOptions::default();
        let tok = CancelToken::never();
        let mut times = Vec::new();
        for _ in 0..RUNS {
            let mut s = Searcher::new();
            s.search(&store, Query::parse("repo", &o), &tok);
            let t = Instant::now();
            let r = s.search(&store, Query::parse("repor", &o), &tok);
            times.push(t.elapsed());
            assert!(matches!(r, SearchOutcome::Complete { refined: true, .. }));
        }
        let (p50, p95) = percentiles(times);
        println!("refine repo -> repor: p50 {p50:.2} ms, p95 {p95:.2} ms");
    }
}
