//! Runs the oracle corpus against the reference copy of Everything 1.5 and
//! writes the golden file (M3.2, `gf_testkit::oracle`).
//!
//! ```text
//! cargo run -p gf-engine --example oracle -- --everything <Everything.exe> [--out <golden>] [--keep]
//! ```
//!
//! What it does, all inside `target/oracle/`:
//!
//! 1. writes the oracle tree as `oracle.efu` and a fresh `Everything.ini`
//!    that indexes no volumes, checks for no updates, keeps no history and
//!    shows no tray icon;
//! 2. starts Everything as the separate instance `gf-oracle` with that
//!    settings file, its own database file and the file list as its only
//!    index (`-instance gf-oracle -config ... -db ... -filelists ... -startup`);
//! 3. waits for the IPC pipe and for the index to hold every row, runs each
//!    corpus query (sorted by name, ascending) and maps the reported paths
//!    to rows;
//! 4. writes the golden file (default `crates/testkit/oracle/golden.txt`)
//!    and closes the instance (`-instance gf-oracle -exit`) unless `--keep`.
//!
//! Your own Everything (another instance) is not touched.

#[cfg(not(windows))]
fn main() {
    eprintln!("the oracle needs Windows and the reference copy of Everything");
    std::process::exit(2);
}

#[cfg(windows)]
fn main() {
    if let Err(e) = windows::run() {
        eprintln!("oracle: {e}");
        std::process::exit(1);
    }
}

#[cfg(windows)]
mod windows {
    use gf_testkit::oracle::client::Client;
    use gf_testkit::oracle::corpus::{self, CORPUS};
    use gf_testkit::oracle::golden::{Entry, Golden, Header};
    use gf_testkit::oracle::ipc::{self, Search};
    use gf_testkit::oracle::tree::OracleTree;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::time::{Duration, Instant};

    const INSTANCE: &str = "gf-oracle";

    /// Settings of the oracle instance: no volumes, no updates, no history;
    /// size, dates and attributes indexed (the defaults leave out date
    /// created and attributes, which the EFU file list has).
    const INI: &str = "[Everything]\r\n\
        auto_include_fixed_volumes=0\r\n\
        auto_include_removable_volumes=0\r\n\
        auto_include_fixed_fat_volumes=0\r\n\
        auto_include_removable_fat_volumes=0\r\n\
        auto_include_fixed_refs_volumes=0\r\n\
        auto_include_removable_refs_volumes=0\r\n\
        auto_include_remote_volumes=0\r\n\
        check_for_updates_on_startup=0\r\n\
        run_in_background=1\r\n\
        show_tray_icon=0\r\n\
        search_history_enabled=0\r\n\
        run_history_enabled=0\r\n\
        filelist_monitor_changes=0\r\n\
        db_auto_save_on_close=0\r\n\
        run_as_admin=0\r\n\
        index_size=1\r\n\
        index_date_modified=1\r\n\
        index_date_created=1\r\n\
        index_attributes=1\r\n";

    struct Args {
        everything: PathBuf,
        out: PathBuf,
        keep: bool,
    }

    fn args() -> Result<Args, String> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut a = Args {
            everything: PathBuf::new(),
            out: root.join("crates/testkit/oracle/golden.txt"),
            keep: false,
        };
        let mut it = std::env::args().skip(1);
        while let Some(arg) = it.next() {
            match arg.as_str() {
                "--everything" => {
                    a.everything = it.next().ok_or("--everything needs a path")?.into()
                }
                "--out" => a.out = it.next().ok_or("--out needs a path")?.into(),
                "--keep" => a.keep = true,
                other => return Err(format!("unknown argument {other}")),
            }
        }
        if a.everything.as_os_str().is_empty() {
            return Err(
                "usage: oracle --everything <Everything.exe> [--out <golden>] [--keep]".into(),
            );
        }
        Ok(a)
    }

    pub fn run() -> Result<(), String> {
        let args = args()?;
        let corpus = corpus::parse(CORPUS)?;
        let tree = OracleTree::build();
        let work = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/oracle");
        std::fs::create_dir_all(&work).map_err(|e| format!("{}: {e}", work.display()))?;
        let work = work.canonicalize().map_err(|e| e.to_string())?;
        let efu = work.join("oracle.efu");
        let ini = work.join("Everything.ini");
        let db = work.join("Everything.db");
        std::fs::write(&efu, &tree.efu).map_err(|e| e.to_string())?;
        std::fs::write(&ini, INI).map_err(|e| e.to_string())?;
        let _ = std::fs::remove_file(&db);

        println!(
            "starting Everything instance {INSTANCE} ({} rows)",
            tree.paths.len()
        );
        Command::new(&args.everything)
            .arg("-instance")
            .arg(INSTANCE)
            .arg("-config")
            .arg(&ini)
            .arg("-db")
            .arg(&db)
            .arg("-filelists")
            .arg(&efu)
            .arg("-startup")
            .spawn()
            .map_err(|e| format!("{}: {e}", args.everything.display()))?;
        let result = query_all(&args, &corpus, &tree);
        if !args.keep {
            let _ = Command::new(&args.everything)
                .args(["-instance", INSTANCE, "-exit"])
                .status();
        }
        let golden = result?;
        std::fs::write(&args.out, golden.write()).map_err(|e| e.to_string())?;
        println!(
            "wrote {} ({} queries)",
            args.out.display(),
            golden.entries.len()
        );
        Ok(())
    }

    fn query_all(
        args: &Args,
        corpus: &[corpus::Query],
        tree: &OracleTree,
    ) -> Result<Golden, String> {
        let _ = args;
        let mut client = Client::connect(INSTANCE, Duration::from_secs(60))
            .map_err(|e| format!("connect: {e}"))?;
        let everything = client.version().map_err(|e| e.to_string())?;
        println!("connected to Everything {everything}");
        // Wait until the file list is indexed: every row found.
        let all = Search {
            text: String::new(),
            flags: ipc::SEARCH_FLAG_FORCE,
            sort: (ipc::PROPERTY_NAME, false),
        };
        let start = Instant::now();
        loop {
            let loaded = client.is_db_loaded().unwrap_or(false);
            let n = client.search(&all).map(|r| r.items.len()).unwrap_or(0);
            if loaded && n == tree.paths.len() {
                break;
            }
            if start.elapsed() > Duration::from_secs(120) {
                return Err(format!(
                    "the index holds {n} of {} rows after 2 minutes (loaded: {loaded})",
                    tree.paths.len()
                ));
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        let rows = tree.rows_by_path();
        let now = jiff::Timestamp::now();
        let header = Header {
            everything,
            tree_hash: tree.hash(),
            rows: tree.paths.len(),
            zone: jiff::tz::TimeZone::system()
                .iana_name()
                .unwrap_or("UTC")
                .to_owned(),
            now: u64::try_from(now.as_nanosecond() / 100).unwrap_or(0) + 116_444_736_000_000_000,
        };
        let mut entries = Vec::with_capacity(corpus.len());
        for (i, q) in corpus.iter().enumerate() {
            let search = Search {
                text: q.text.clone(),
                flags: q.flags.ipc() | ipc::SEARCH_FLAG_FORCE,
                sort: (ipc::PROPERTY_NAME, false),
            };
            let entry = match client.search(&search) {
                Ok(r) => {
                    let mut found = Vec::with_capacity(r.items.len());
                    let mut unknown = Vec::new();
                    for item in &r.items {
                        let key = item.full_path.trim_end_matches('\\').to_ascii_lowercase();
                        match rows.get(&key) {
                            Some(&row) => found.push(row as u32),
                            None => unknown.push(item.full_path.clone()),
                        }
                    }
                    Entry {
                        query: q.clone(),
                        counts: (r.folders, r.files),
                        rows: Ok(found),
                        unknown,
                    }
                }
                Err(e) => {
                    // A refused search may leave the pipe in any state.
                    client = Client::connect(INSTANCE, Duration::from_secs(10))
                        .map_err(|e| format!("reconnect: {e}"))?;
                    Entry {
                        query: q.clone(),
                        counts: (0, 0),
                        rows: Err(e.to_string()),
                        unknown: Vec::new(),
                    }
                }
            };
            if (i + 1) % 100 == 0 {
                println!("{} of {} queries", i + 1, corpus.len());
            }
            entries.push(entry);
        }
        Ok(Golden { header, entries })
    }
}
