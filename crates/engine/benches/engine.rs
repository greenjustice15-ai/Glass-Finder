//! M1.8 criterion suite: store build, the ten benchmark queries, typing one
//! more character (refinement), sort switches, sort data, snapshot save and
//! load, all on the deterministic synthetic tree of `gf-testkit`.
//!
//! ```text
//! cargo bench -p gf-engine                          # 1M entries
//! $env:GF_BENCH_ENTRIES=2000000; cargo bench -p gf-engine -- query
//! ```
//!
//! Criterion reports means and medians with confidence intervals and compares
//! each run with the last one (`target/criterion`), which is what a regression
//! check needs. The p50/p95/p99 tables and bytes per entry of
//! `docs/BENCHMARKS.md` come from the `bench_report` example.

use criterion::{BatchSize, BenchmarkId, Criterion, Throughput, criterion_group, criterion_main};
use gf_engine::index::snapshot;
use gf_engine::index::store::{
    BuildEntry, ColumnConfig, Kind, Meta, Name, Store, StoreBuilder, UNKNOWN_U64,
};
use gf_engine::query::{CancelToken, Query, SearchOptions, Searcher};
use gf_engine::results::{SortColumn, SortIndex, SortedResults};
use gf_testkit::synth::{SynthSpec, SynthTree};
use std::hint::black_box;
use std::sync::OnceLock;
use std::time::Duration;

/// The ten benchmark queries (also in `bench_report` and BENCHMARKS.md).
const QUERIES: &[(&str, &str)] = &[
    ("short_substring", "rep"),
    ("long_substring", "controller"),
    ("multi_term_and", "report final pdf"),
    ("or", "invoice|budget"),
    ("negation", "photo !jpg"),
    ("wildcard", "*.mp3"),
    ("path_term", "\\src\\main"),
    ("case", "case:Report"),
    ("file_term", "file:config"),
    ("regex", "regex:^report.*\\.pdf$"),
];

const COLUMNS: &[(&str, SortColumn)] = &[
    ("name", SortColumn::Name),
    ("path", SortColumn::Path),
    ("size", SortColumn::Size),
    ("date_modified", SortColumn::DateModified),
];

fn entries() -> usize {
    std::env::var("GF_BENCH_ENTRIES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1_000_000)
}

fn tree() -> &'static SynthTree {
    static TREE: OnceLock<SynthTree> = OnceLock::new();
    TREE.get_or_init(|| SynthSpec::new(entries()).generate().expect("spec"))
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

fn store() -> &'static (Store, SortIndex) {
    static STORE: OnceLock<(Store, SortIndex)> = OnceLock::new();
    STORE.get_or_init(|| {
        let s = build(tree());
        let sort = SortIndex::build(&s);
        (s, sort)
    })
}

fn bench_build(c: &mut Criterion) {
    let tree = tree();
    let mut g = c.benchmark_group("build");
    g.sample_size(10);
    g.throughput(Throughput::Elements(tree.len() as u64));
    g.bench_function(BenchmarkId::new("store", tree.len()), |b| {
        b.iter(|| black_box(build(tree)));
    });
    let (store, _) = store();
    g.bench_function(BenchmarkId::new("sort_data", tree.len()), |b| {
        b.iter(|| black_box(SortIndex::build(store)));
    });
    g.finish();
}

fn bench_queries(c: &mut Criterion) {
    let (store, _) = store();
    let options = SearchOptions::default();
    let token = CancelToken::never();
    let mut g = c.benchmark_group("query");
    g.sample_size(30);
    for (label, text) in QUERIES {
        g.bench_function(*label, |b| {
            b.iter(|| {
                // Parse and plan are part of a keystroke's cost.
                let q = Query::parse(text, &options);
                black_box(q.search(store, &token).expect("complete").len())
            });
        });
    }
    g.bench_function("refine_repo_repor", |b| {
        b.iter_batched(
            || {
                let mut s = Searcher::new();
                s.search(store, Query::parse("repo", &options), &token);
                s
            },
            |mut s| black_box(s.search(store, Query::parse("repor", &options), &token)),
            BatchSize::SmallInput,
        );
    });
    g.finish();
}

fn bench_sort(c: &mut Criterion) {
    let (store, sort) = store();
    let token = CancelToken::never();
    let rep = Query::parse("rep", &SearchOptions::default())
        .search(store, &token)
        .expect("complete");
    let mut g = c.benchmark_group("sort_switch");
    g.sample_size(30);
    for (label, column) in COLUMNS {
        g.bench_function(BenchmarkId::new("everything", label), |b| {
            b.iter(|| black_box(SortedResults::everything(store, sort, *column, false).len()));
        });
        g.bench_function(BenchmarkId::new("rep", label), |b| {
            b.iter(|| black_box(SortedResults::new(store, sort, &rep, *column, false).len()));
        });
    }
    g.finish();
}

fn bench_snapshot(c: &mut Criterion) {
    let (store, sort) = store();
    let dir = std::env::temp_dir().join(format!("gf-bench-{}", std::process::id()));
    let path = dir.join(snapshot::FILE_NAME);
    let mut g = c.benchmark_group("snapshot");
    g.sample_size(10);
    g.measurement_time(Duration::from_secs(10));
    g.bench_function("save", |b| {
        b.iter(|| black_box(snapshot::save(&path, store, Some(sort), &[]).expect("save")));
    });
    snapshot::save(&path, store, Some(sort), &[]).expect("save");
    g.bench_function("load", |b| {
        b.iter(|| black_box(snapshot::load(&path).expect("load").store.len()));
    });
    g.finish();
    let _ = std::fs::remove_dir_all(&dir);
}

criterion_group!(
    benches,
    bench_build,
    bench_queries,
    bench_sort,
    bench_snapshot
);
criterion_main!(benches);
