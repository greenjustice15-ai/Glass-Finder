//! Reads a drive's MFT directly (`DirectNtfs`, M1.5) and reports time, entry
//! counts and memory; with `--compare`, crawls the same drive with the folder
//! crawler afterwards and lists the differences. Windows only; needs an
//! elevated (administrator) terminal.
//!
//! ```text
//! cargo run --release -p gf-engine --example ntfs_measure -- C: [--rounds=3] [--compare]
//! ```

#[cfg(windows)]
fn main() {
    windows_main::run();
}

#[cfg(not(windows))]
fn main() {
    eprintln!("ntfs_measure reads a Windows volume and runs on Windows only");
    std::process::exit(2);
}

#[cfg(windows)]
mod windows_main {
    use gf_engine::index::store::{ColumnConfig, Store};
    use gf_engine::source::crawler::{CrawlOptions, CrawlProgress, CrawlRoot, crawl};
    use gf_engine::source::ntfs::volume::{DirectNtfs, ScanError, ScanOptions, ScanProgress};
    use std::collections::HashMap;
    use std::sync::atomic::AtomicBool;
    use std::time::Instant;

    pub fn run() {
        let mut letter = 'C';
        let mut rounds = 3;
        let mut compare = false;
        for a in std::env::args().skip(1) {
            if a == "--compare" {
                compare = true;
            } else if let Some(n) = a.strip_prefix("--rounds=") {
                rounds = n.parse().unwrap_or(3);
            } else if let Some(c) = a.chars().next().filter(char::is_ascii_alphabetic) {
                letter = c.to_ascii_uppercase();
            } else {
                eprintln!("usage: ntfs_measure [C:] [--rounds=3] [--compare]");
                std::process::exit(2);
            }
        }

        let t = Instant::now();
        let volume = match DirectNtfs::open_drive(letter) {
            Ok(v) => v,
            Err(ScanError::Io(e)) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                eprintln!("cannot open \\\\.\\{letter}: ({e}); run this in an elevated terminal");
                std::process::exit(1);
            }
            Err(e) => {
                eprintln!("cannot read {letter}: as NTFS: {e}");
                std::process::exit(1);
            }
        };
        let boot = volume.boot();
        println!(
            "volume {letter}: opened in {:.0} ms; cluster {} B, record {} B, {} MFT records ({:.0} MB) in {} runs",
            t.elapsed().as_secs_f64() * 1e3,
            boot.cluster_size,
            boot.record_size,
            volume.record_count(),
            (volume.record_count() * u64::from(boot.record_size)) as f64 / 1e6,
            volume.mft_runs().len()
        );

        let options = ScanOptions::drive(letter);
        let mut store = None;
        for round in 1..=rounds.max(1) {
            let progress = ScanProgress::default();
            let scan = volume
                .scan(&options, &progress, &AtomicBool::new(false))
                .unwrap_or_else(|e| {
                    eprintln!("scan failed: {e}");
                    std::process::exit(1);
                });
            let r = &scan.report;
            let n = scan.store.len();
            println!(
                "scan {round}: {:.2} s ({:.2} s waiting for reads), {} entries, {:.0} entries/s, {:.0} MB/s",
                scan.elapsed.as_secs_f64(),
                r.read_time.as_secs_f64(),
                n,
                n as f64 / scan.elapsed.as_secs_f64(),
                r.bytes_read as f64 / 1e6 / scan.elapsed.as_secs_f64()
            );
            if round == 1 {
                let folders = scan
                    .store
                    .iter()
                    .filter(|&id| scan.store.is_folder(id))
                    .count();
                println!(
                    "  {folders} folders, {} files; {} records in use ({} extension), {} hard-link names, \
                     {} bad records, {} system entries skipped, {} nameless, {} stray extensions, {} orphans ({} dropped)",
                    n - folders,
                    r.in_use,
                    r.extension_records,
                    r.hard_link_names,
                    r.bad_records,
                    r.system_skipped,
                    r.nameless,
                    r.stray_extensions,
                    r.orphans.len(),
                    r.build.dropped
                );
                let mem = scan.store.heap_bytes();
                println!(
                    "  store: {:.1} MB, {:.1} bytes per entry (MFT sequence column {:.1} MB, record column {:.1} MB)",
                    mem.total() as f64 / 1e6,
                    mem.total() as f64 / n as f64,
                    mem.mft_sequence as f64 / 1e6,
                    mem.mft_record as f64 / 1e6
                );
            }
            store = Some(scan.store);
        }
        let Some(ntfs) = store else { return };

        if compare {
            let t = Instant::now();
            let crawled = crawl(
                &[CrawlRoot::drive(letter)],
                &CrawlOptions {
                    columns: ColumnConfig::DEFAULT,
                    ..CrawlOptions::default()
                },
                &CrawlProgress::default(),
                &AtomicBool::new(false),
                |_| {},
            )
            .expect("not cancelled");
            println!(
                "crawl: {:.2} s, {} entries, {} folders not listed",
                t.elapsed().as_secs_f64(),
                crawled.store.len(),
                crawled.errors
            );
            diff(&ntfs, &crawled.store);
        }
    }

    /// (folder, size of a file)
    fn by_path(s: &Store) -> HashMap<String, (bool, Option<u64>)> {
        s.iter()
            .map(|id| {
                let folder = s.is_folder(id);
                let size = if folder { None } else { s.size(id) };
                (s.full_path(id).to_lowercase(), (folder, size))
            })
            .collect()
    }

    fn diff(ntfs: &Store, crawled: &Store) {
        let a = by_path(ntfs);
        let b = by_path(crawled);
        let mut only_ntfs: Vec<&String> = a.keys().filter(|k| !b.contains_key(*k)).collect();
        let mut only_crawl: Vec<&String> = b.keys().filter(|k| !a.contains_key(*k)).collect();
        let mut kind: Vec<&String> = Vec::new();
        let mut size: Vec<(&String, Option<u64>, Option<u64>)> = Vec::new();
        for (k, va) in &a {
            if let Some(vb) = b.get(k) {
                if va.0 != vb.0 {
                    kind.push(k);
                } else if va.1 != vb.1 {
                    size.push((k, va.1, vb.1));
                }
            }
        }
        only_ntfs.sort();
        only_crawl.sort();
        kind.sort();
        size.sort();
        println!(
            "compare: {} in both, {} only in the MFT scan, {} only in the crawl, {} folder/file differences, {} file size differences",
            a.len() - only_ntfs.len(),
            only_ntfs.len(),
            only_crawl.len(),
            kind.len(),
            size.len()
        );
        let show = |title: &str, items: Vec<String>| {
            if !items.is_empty() {
                println!(
                    "  {title} (first {} of {}):",
                    items.len().min(15),
                    items.len()
                );
                for i in items.iter().take(15) {
                    println!("    {i}");
                }
            }
        };
        show(
            "only in the MFT scan",
            only_ntfs.iter().map(|s| (*s).clone()).collect(),
        );
        show(
            "only in the crawl",
            only_crawl.iter().map(|s| (*s).clone()).collect(),
        );
        show("folder/file", kind.iter().map(|s| (*s).clone()).collect());
        show(
            "size (MFT, crawl)",
            size.iter()
                .map(|(k, x, y)| format!("{k}: {x:?} vs {y:?}"))
                .collect(),
        );
    }
}
