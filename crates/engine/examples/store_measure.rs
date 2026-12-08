//! M1.2 measurements: generator time, store build time, bytes per entry, and
//! EFU write and read times, for the synthetic 1M and 5M trees.
//!
//! ```text
//! cargo run --release -p gf-engine --example store_measure          # 1M and 5M
//! cargo run --release -p gf-engine --example store_measure -- 1000000
//! ```

use gf_engine::efu::{EfuReadOptions, read_efu, write_efu};
use gf_engine::index::store::{
    BuildEntry, ColumnConfig, Kind, Meta, Name, Store, StoreBuilder, UNKNOWN_U64,
};
use gf_testkit::synth::{SynthSpec, SynthTree};
use std::time::{Duration, Instant};

fn build(tree: &SynthTree, columns: ColumnConfig) -> Store {
    let mut builder = StoreBuilder::with_capacity(columns, tree.len());
    for e in tree.iter() {
        builder
            .add(BuildEntry {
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
    builder.build().0
}

fn ms(d: Duration) -> String {
    format!("{:.0} ms", d.as_secs_f64() * 1000.0)
}

fn measure(entries: usize) {
    println!("== {entries} entries");
    let t = Instant::now();
    let tree = SynthSpec::new(entries).generate().expect("spec");
    println!("generate:                 {}", ms(t.elapsed()));

    let t = Instant::now();
    let efu = tree.efu_bytes();
    println!(
        "generator EFU text:       {} ({} MB)",
        ms(t.elapsed()),
        efu.len() / 1_000_000
    );

    let t = Instant::now();
    let store = build(&tree, ColumnConfig::DEFAULT);
    let build_time = t.elapsed();
    let mem = store.heap_bytes();
    let n = store.len() as f64;
    println!(
        "build (default columns):  {} ({:.1} M entries/s)",
        ms(build_time),
        n / build_time.as_secs_f64() / 1e6
    );
    println!(
        "bytes per entry:          {:.1} (offsets {:.1}, pool {:.1}, parents {:.1}, flags {:.1}, size {:.1}, date modified {:.1})",
        mem.columns_total() as f64 / n,
        mem.name_offsets as f64 / n,
        mem.name_pool as f64 / n,
        mem.parents as f64 / n,
        mem.flags as f64 / n,
        mem.size as f64 / n,
        mem.date_modified as f64 / n,
    );
    let mut with_children = store.clone();
    let t = Instant::now();
    with_children.ensure_children();
    println!(
        "children index:           {} ({:.1} bytes per entry)",
        ms(t.elapsed()),
        with_children.heap_bytes().children_index as f64 / n
    );
    drop(with_children);

    let t = Instant::now();
    let mut out = Vec::with_capacity(efu.len());
    write_efu(&store, &mut out).expect("write");
    println!(
        "write_efu (default cols): {} ({} MB)",
        ms(t.elapsed()),
        out.len() / 1_000_000
    );
    drop(out);
    drop(store);

    let t = Instant::now();
    let (from_efu, report) = read_efu(&efu, &EfuReadOptions::default()).expect("read");
    println!(
        "read_efu (default cols):  {} ({} rows, {} skipped)",
        ms(t.elapsed()),
        report.rows,
        report.skipped_rows
    );
    let t = Instant::now();
    let mut out = Vec::with_capacity(efu.len());
    write_efu(&from_efu, &mut out).expect("write");
    println!("write_efu again:          {}", ms(t.elapsed()));
    drop(from_efu);

    let all = ColumnConfig {
        date_accessed: false,
        ..ColumnConfig::ALL
    };
    let t = Instant::now();
    let (full, _) = read_efu(
        &efu,
        &EfuReadOptions {
            columns: all,
            base_dir: None,
        },
    )
    .expect("read");
    let read_all = t.elapsed();
    let mut out = Vec::with_capacity(efu.len());
    let t = Instant::now();
    write_efu(&full, &mut out).expect("write");
    let write_all = t.elapsed();
    println!(
        "EFU columns (+created, attributes): read {}, write {}, {:.1} bytes per entry, identical output: {}",
        ms(read_all),
        ms(write_all),
        full.heap_bytes().columns_total() as f64 / n,
        out == efu
    );
}

fn main() {
    let sizes: Vec<usize> = std::env::args()
        .skip(1)
        .map(|a| a.parse().expect("entry count"))
        .collect();
    let sizes = if sizes.is_empty() {
        vec![1_000_000, 5_000_000]
    } else {
        sizes
    };
    for n in sizes {
        measure(n);
    }
}
