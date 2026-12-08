//! Crawls real folders and reports time, entry counts and memory.
//!
//! ```text
//! cargo run --release -p gf-engine --example crawl_measure -- C:\ [D:\ ...]
//! ```
//!
//! A drive root such as `C:\` gets the root name `C:`; other folders keep
//! their path as the root name. `GF_CRAWL_THREADS` overrides the thread count.
//! The index is then saved as a snapshot in the temp folder and loaded back
//! (M1.7), three times each, and removed.

use gf_engine::index::snapshot;
use gf_engine::index::store::ColumnConfig;
use gf_engine::results::SortIndex;
use gf_engine::source::crawler::{CrawlOptions, CrawlProgress, CrawlRoot, crawl};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

fn main() {
    let roots: Vec<CrawlRoot> = std::env::args()
        .skip(1)
        .map(|a| {
            let b = a.as_bytes();
            if b.len() <= 3 && b.len() >= 2 && b[1] == b':' {
                CrawlRoot::drive(char::from(b[0]))
            } else {
                CrawlRoot {
                    path: a.clone().into(),
                    name: a.trim_end_matches(['\\', '/']).to_owned(),
                }
            }
        })
        .collect();
    if roots.is_empty() {
        eprintln!("usage: crawl_measure <folder> [<folder> ...]");
        std::process::exit(2);
    }
    let threads = std::env::var("GF_CRAWL_THREADS")
        .ok()
        .and_then(|t| t.parse().ok())
        .unwrap_or(0);
    let options = CrawlOptions {
        columns: ColumnConfig::DEFAULT,
        threads,
        partial_every: None,
    };
    let progress = CrawlProgress::default();
    let done = AtomicBool::new(false);
    let crawl = std::thread::scope(|s| {
        let watcher = s.spawn(|| {
            let start = Instant::now();
            while !done.load(std::sync::atomic::Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(500));
                eprintln!(
                    "{:>6.1} s  {:>10} entries  {:>8} folders  {:>6} errors",
                    start.elapsed().as_secs_f64(),
                    progress.entries(),
                    progress.folders_listed(),
                    progress.errors()
                );
            }
        });
        let c = crawl(&roots, &options, &progress, &AtomicBool::new(false), |_| {});
        done.store(true, std::sync::atomic::Ordering::Relaxed);
        let _ = watcher.join();
        c
    })
    .expect("not cancelled");
    let store = crawl.store;
    let mem = store.heap_bytes();
    let n = store.len();
    let folders = store.iter().filter(|&id| store.is_folder(id)).count();
    println!(
        "crawl: {:.2} s, {} entries ({} folders, {} files), {} errors, {:.0} entries/s",
        crawl.elapsed.as_secs_f64(),
        n,
        folders,
        n - folders,
        crawl.errors,
        n as f64 / crawl.elapsed.as_secs_f64()
    );
    println!(
        "store: {:.1} MB, {:.1} bytes per entry",
        mem.total() as f64 / 1e6,
        mem.total() as f64 / n as f64
    );
    let t = Instant::now();
    let sort = SortIndex::build(&store);
    println!(
        "sort index: {:.0} ms, {:.1} MB, {:.1} bytes per entry",
        t.elapsed().as_secs_f64() * 1e3,
        sort.heap_bytes() as f64 / 1e6,
        sort.heap_bytes() as f64 / n as f64
    );

    let path = std::env::temp_dir()
        .join(format!("gf-crawl-measure-{}", std::process::id()))
        .join(snapshot::FILE_NAME);
    for round in 1..=3 {
        let t = Instant::now();
        let bytes = snapshot::save(&path, &store, Some(&sort), &[]).expect("save the snapshot");
        let saved = t.elapsed();
        let t = Instant::now();
        let loaded = snapshot::load(&path).expect("load the snapshot");
        let load = t.elapsed();
        assert_eq!(loaded.store.len(), n);
        assert!(loaded.sort.is_some());
        println!(
            "snapshot {round}: {:.1} MB, save {:.0} ms, load {:.0} ms",
            bytes as f64 / 1e6,
            saved.as_secs_f64() * 1e3,
            load.as_secs_f64() * 1e3
        );
    }
    if let Some(dir) = path.parent() {
        let _ = std::fs::remove_dir_all(dir);
    }
}
