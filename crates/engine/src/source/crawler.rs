//! The folder crawler: lists every folder below a set of roots in parallel and
//! builds a [`Store`] from what it finds (the crawler part of M1.5, brought
//! forward for the Phase 2 app).
//!
//! Every folder is one task on a dedicated rayon pool. A task lists its folder
//! with [`std::fs::read_dir`] (on Windows `FindFirstFileExW`; size, dates and
//! attributes come from the listing, so there is no extra call per file),
//! takes a block of keys for the entries, sends them as one batch to the
//! collecting thread, and spawns a task per subfolder. The collector adds the
//! batches to a [`StoreBuilder`]. A folder's batch is always sent before its
//! subfolders' tasks start, so parents reach the builder before their children.
//!
//! - Symbolic links and junctions are listed (a link to a folder as a folder,
//!   like Everything) but never followed, so there are no cycles.
//! - Folders that cannot be listed (access denied, removed meanwhile) are
//!   counted in [`CrawlProgress::errors`] and skipped.
//! - While crawling, the collector can hand out stores built from what was
//!   found so far ([`CrawlOptions::partial_every`]), so search works before the
//!   crawl ends.

use crate::index::store::{
    BuildEntry, BuildReport, ColumnConfig, Kind, Meta, NameBuf, Store, StoreBuilder,
};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// A folder to crawl, with the name its root entry gets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CrawlRoot {
    /// Where to list, for example `C:\`.
    pub path: PathBuf,
    /// The root entry's name, for example `C:` (Everything's form, 3.2).
    pub name: String,
}

impl CrawlRoot {
    /// The root of a drive: path `X:\`, name `X:`.
    pub fn drive(letter: char) -> Self {
        let letter = letter.to_ascii_uppercase();
        Self {
            path: PathBuf::from(format!("{letter}:\\")),
            name: format!("{letter}:"),
        }
    }
}

/// How to crawl.
#[derive(Clone, Copy, Debug)]
pub struct CrawlOptions {
    /// Optional columns of the store.
    pub columns: ColumnConfig,
    /// Worker threads; 0 picks twice the number of CPUs (listing folders
    /// waits on the disk, so more threads than cores pay off), at most 32.
    pub threads: usize,
    /// When set, a store built from the entries found so far is handed out
    /// this long after the start, then at doubling intervals (at most 8 s).
    pub partial_every: Option<Duration>,
}

impl Default for CrawlOptions {
    fn default() -> Self {
        Self {
            columns: ColumnConfig::DEFAULT,
            threads: 0,
            partial_every: None,
        }
    }
}

/// Counters a crawl updates while it runs; read them from any thread.
#[derive(Debug, Default)]
pub struct CrawlProgress {
    entries: AtomicU64,
    folders: AtomicU64,
    errors: AtomicU64,
}

impl CrawlProgress {
    /// Entries found so far, roots included.
    pub fn entries(&self) -> u64 {
        self.entries.load(Ordering::Relaxed)
    }

    /// Folders listed so far.
    pub fn folders_listed(&self) -> u64 {
        self.folders.load(Ordering::Relaxed)
    }

    /// Folders that could not be listed and entries whose name was rejected.
    pub fn errors(&self) -> u64 {
        self.errors.load(Ordering::Relaxed)
    }
}

/// The crawl was cancelled; nothing was built.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CrawlCancelled;

/// A finished crawl.
#[derive(Debug)]
pub struct Crawl {
    /// The index.
    pub store: Store,
    /// What the builder reported (orphans should not occur).
    pub report: BuildReport,
    /// Folders that could not be listed and entries skipped for their name.
    pub errors: u64,
    /// Time from the start to the built store.
    pub elapsed: Duration,
}

/// The entries of one listed folder.
struct Batch {
    parent: u64,
    first_key: u64,
    kinds: Vec<Kind>,
    names: Vec<u8>,
    ends: Vec<u32>,
    meta: Vec<Meta>,
}

impl Batch {
    fn new(parent: u64) -> Self {
        Self {
            parent,
            first_key: 0,
            kinds: Vec::new(),
            names: Vec::new(),
            ends: Vec::new(),
            meta: Vec::new(),
        }
    }

    fn len(&self) -> usize {
        self.kinds.len()
    }

    fn push(&mut self, kind: Kind, name: &NameBuf, meta: Meta) {
        self.kinds.push(kind);
        self.names.extend_from_slice(name.as_bytes());
        self.ends.push(self.names.len() as u32);
        self.meta.push(meta);
    }
}

struct Shared<'a> {
    next_key: AtomicU64,
    progress: &'a CrawlProgress,
    cancel: &'a AtomicBool,
}

/// Crawls `roots` and builds a store of everything below them.
///
/// `on_partial` receives the partial stores asked for by
/// [`CrawlOptions::partial_every`], on the calling thread. Returns
/// [`CrawlCancelled`] as soon as `cancel` is set.
///
/// # Panics
///
/// When the worker thread pool cannot be created.
pub fn crawl(
    roots: &[CrawlRoot],
    options: &CrawlOptions,
    progress: &CrawlProgress,
    cancel: &AtomicBool,
    mut on_partial: impl FnMut(Store),
) -> Result<Crawl, CrawlCancelled> {
    let start = Instant::now();
    let threads = if options.threads == 0 {
        std::thread::available_parallelism().map_or(4, |n| n.get() * 2)
    } else {
        options.threads
    }
    .clamp(1, 32);
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .thread_name(|i| format!("gf-crawl-{i}"))
        .build()
        .expect("create the crawler thread pool");

    let shared = Shared {
        next_key: AtomicU64::new(roots.len() as u64),
        progress,
        cancel,
    };
    let mut builder = StoreBuilder::with_capacity(options.columns, 1 << 16);
    for (key, root) in roots.iter().enumerate() {
        let name = NameBuf::new(&root.name)
            .unwrap_or_else(|_| NameBuf::new("?").expect("a one-character name is valid"));
        let meta = fs::metadata(&root.path).map_or(Meta::UNKNOWN, |m| meta_of(&m));
        builder
            .add(BuildEntry {
                key: key as u64,
                parent: None,
                name: name.as_name(),
                kind: Kind::Folder,
                meta,
                reconstructed: false,
            })
            .map_err(|_| CrawlCancelled)?;
        progress.entries.fetch_add(1, Ordering::Relaxed);
    }

    let (tx, rx) = mpsc::channel::<Batch>();
    let mut next_partial = options.partial_every.map(|d| (start + d, d));
    std::thread::scope(|s| {
        let shared = &shared;
        s.spawn(move || {
            pool.scope(|scope| {
                for (key, root) in roots.iter().enumerate() {
                    let tx = tx.clone();
                    let path = root.path.clone();
                    scope.spawn(move |scope| visit(scope, path, key as u64, shared, tx));
                }
            });
            drop(tx);
        });
        loop {
            let timeout = next_partial.map_or(Duration::from_millis(200), |(at, _)| {
                at.saturating_duration_since(Instant::now())
            });
            match rx.recv_timeout(timeout) {
                Ok(batch) => add_batch(&mut builder, &batch),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
            if let Some((at, every)) = next_partial
                && Instant::now() >= at
                && !cancel.load(Ordering::Relaxed)
            {
                on_partial(builder.clone().build().0);
                let every = (every * 2).clamp(Duration::from_millis(250), Duration::from_secs(8));
                next_partial = Some((Instant::now() + every, every));
            }
        }
    });
    if cancel.load(Ordering::Relaxed) {
        return Err(CrawlCancelled);
    }
    let (store, report) = builder.build();
    Ok(Crawl {
        store,
        report,
        errors: progress.errors(),
        elapsed: start.elapsed(),
    })
}

fn add_batch(builder: &mut StoreBuilder, batch: &Batch) {
    let mut start = 0usize;
    for i in 0..batch.len() {
        let end = batch.ends[i] as usize;
        let name = crate::index::store::Name::from_wtf8(&batch.names[start..end])
            .expect("batch names were validated");
        start = end;
        // Only fails past 4 billion entries or a 4 GiB name pool.
        let _ = builder.add(BuildEntry {
            key: batch.first_key + i as u64,
            parent: Some(batch.parent),
            name,
            kind: batch.kinds[i],
            meta: batch.meta[i],
            reconstructed: false,
        });
    }
}

fn visit<'s>(
    scope: &rayon::Scope<'s>,
    dir: PathBuf,
    key: u64,
    shared: &'s Shared<'s>,
    tx: mpsc::Sender<Batch>,
) {
    if shared.cancel.load(Ordering::Relaxed) {
        return;
    }
    let Ok(listing) = fs::read_dir(&dir) else {
        shared.progress.errors.fetch_add(1, Ordering::Relaxed);
        return;
    };
    let mut batch = Batch::new(key);
    let mut subfolders: Vec<(usize, PathBuf)> = Vec::new();
    let mut skipped = 0u64;
    for entry in listing {
        let Ok(entry) = entry else {
            skipped += 1;
            continue;
        };
        let Some(name) = name_of(&entry.file_name()) else {
            skipped += 1;
            continue;
        };
        let Ok(meta) = entry.metadata() else {
            skipped += 1;
            continue;
        };
        let (folder, descend) = classify(&meta);
        if descend {
            subfolders.push((batch.len(), entry.path()));
        }
        let kind = if folder { Kind::Folder } else { Kind::File };
        batch.push(kind, &name, meta_of(&meta));
    }
    if skipped > 0 {
        shared.progress.errors.fetch_add(skipped, Ordering::Relaxed);
    }
    let n = batch.len() as u64;
    batch.first_key = shared.next_key.fetch_add(n, Ordering::Relaxed);
    let first_key = batch.first_key;
    shared.progress.entries.fetch_add(n, Ordering::Relaxed);
    shared.progress.folders.fetch_add(1, Ordering::Relaxed);
    if n > 0 && tx.send(batch).is_err() {
        return;
    }
    for (i, path) in subfolders {
        let tx = tx.clone();
        scope.spawn(move |scope| visit(scope, path, first_key + i as u64, shared, tx));
    }
}

/// The entry's name as stored, or `None` if the store cannot hold it.
fn name_of(name: &std::ffi::OsStr) -> Option<NameBuf> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt as _;
        let units: Vec<u16> = name.encode_wide().collect();
        NameBuf::from_utf16(&units).ok()
    }
    #[cfg(not(windows))]
    {
        NameBuf::new(&name.to_string_lossy()).ok()
    }
}

/// (shown as a folder, listed below): links to folders are folders that are
/// not followed.
fn classify(meta: &fs::Metadata) -> (bool, bool) {
    let link = meta.file_type().is_symlink();
    #[cfg(windows)]
    let folder = {
        use std::os::windows::fs::MetadataExt as _;
        const DIRECTORY: u32 = 0x10;
        meta.file_attributes() & DIRECTORY != 0
    };
    #[cfg(not(windows))]
    let folder = meta.is_dir();
    (folder, folder && !link)
}

fn meta_of(meta: &fs::Metadata) -> Meta {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt as _;
        Meta {
            size: meta.file_size(),
            date_modified: meta.last_write_time(),
            date_created: meta.creation_time(),
            date_accessed: meta.last_access_time(),
            attributes: meta.file_attributes(),
        }
    }
    #[cfg(not(windows))]
    {
        Meta {
            size: meta.len(),
            date_modified: meta
                .modified()
                .map_or(crate::index::store::UNKNOWN_U64, filetime),
            date_created: meta
                .created()
                .map_or(crate::index::store::UNKNOWN_U64, filetime),
            date_accessed: meta
                .accessed()
                .map_or(crate::index::store::UNKNOWN_U64, filetime),
            attributes: if meta.is_dir() {
                crate::index::store::ATTRIBUTE_DIRECTORY
            } else {
                0
            },
        }
    }
}

/// FILETIME (100 ns ticks since 1601 UTC) of a system time.
pub fn filetime(t: std::time::SystemTime) -> u64 {
    const UNIX_TO_1601: u64 = 116_444_736_000_000_000;
    match t.duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => UNIX_TO_1601 + d.as_secs() * 10_000_000 + u64::from(d.subsec_nanos() / 100),
        Err(e) => {
            let d = e.duration();
            UNIX_TO_1601
                .saturating_sub(d.as_secs() * 10_000_000 + u64::from(d.subsec_nanos() / 100))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::store::EntryId;
    use std::collections::BTreeMap;
    use std::path::Path;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            static N: AtomicU64 = AtomicU64::new(0);
            let p = std::env::temp_dir().join(format!(
                "gf-crawl-{tag}-{}-{}",
                std::process::id(),
                N.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = fs::remove_dir_all(&p);
            fs::create_dir_all(&p).unwrap();
            Self(p)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn tree(dir: &Path) {
        for d in ["a", "a/b", "a/b/c", "empty", "ünï"] {
            fs::create_dir_all(dir.join(d)).unwrap();
        }
        for (f, len) in [
            ("top.txt", 3),
            ("a/one.bin", 10),
            ("a/b/two.bin", 20),
            ("a/b/c/three.md", 5),
            ("ünï/naïve.txt", 7),
        ] {
            fs::write(dir.join(f), vec![b'x'; len]).unwrap();
        }
    }

    fn by_path(store: &Store) -> BTreeMap<String, (bool, u64)> {
        store
            .iter()
            .map(|id| {
                (
                    store.full_path(id),
                    (store.is_folder(id), store.size(id).unwrap()),
                )
            })
            .collect()
    }

    fn run(root: &Path, options: &CrawlOptions) -> Crawl {
        let roots = [CrawlRoot {
            path: root.to_path_buf(),
            name: "R:".into(),
        }];
        crawl(
            &roots,
            options,
            &CrawlProgress::default(),
            &AtomicBool::new(false),
            |_| {},
        )
        .unwrap()
    }

    #[test]
    fn crawls_every_entry_with_sizes() {
        let dir = TempDir::new("all");
        tree(&dir.0);
        let c = run(&dir.0, &CrawlOptions::default());
        assert_eq!(c.errors, 0);
        assert!(c.report.orphans.is_empty());
        let got = by_path(&c.store);
        let want: BTreeMap<String, (bool, u64)> = [
            ("R:", (true, 45)),
            ("R:\\top.txt", (false, 3)),
            ("R:\\a", (true, 35)),
            ("R:\\a\\one.bin", (false, 10)),
            ("R:\\a\\b", (true, 25)),
            ("R:\\a\\b\\two.bin", (false, 20)),
            ("R:\\a\\b\\c", (true, 5)),
            ("R:\\a\\b\\c\\three.md", (false, 5)),
            ("R:\\empty", (true, 0)),
            ("R:\\ünï", (true, 7)),
            ("R:\\ünï\\naïve.txt", (false, 7)),
        ]
        .into_iter()
        .map(|(p, v)| (p.to_owned(), v))
        .collect();
        assert_eq!(got, want);
        assert!(c.store.parent_order_intact());
        assert!(c.store.date_modified(EntryId::new(1)).unwrap() > 116_444_736_000_000_000);
    }

    #[test]
    fn one_thread_gives_the_same_entries() {
        let dir = TempDir::new("one");
        tree(&dir.0);
        let many = run(&dir.0, &CrawlOptions::default());
        let one = run(
            &dir.0,
            &CrawlOptions {
                threads: 1,
                ..CrawlOptions::default()
            },
        );
        assert_eq!(by_path(&many.store), by_path(&one.store));
    }

    #[test]
    fn a_missing_root_is_an_error_not_a_failure() {
        let dir = TempDir::new("missing");
        let c = run(&dir.0.join("nope"), &CrawlOptions::default());
        assert_eq!(c.store.len(), 1);
        assert_eq!(c.errors, 1);
    }

    #[test]
    fn cancel_stops_the_crawl() {
        let dir = TempDir::new("cancel");
        tree(&dir.0);
        let roots = [CrawlRoot {
            path: dir.0.clone(),
            name: "R:".into(),
        }];
        let r = crawl(
            &roots,
            &CrawlOptions::default(),
            &CrawlProgress::default(),
            &AtomicBool::new(true),
            |_| {},
        );
        assert_eq!(r.unwrap_err(), CrawlCancelled);
    }

    #[test]
    fn partial_stores_are_handed_out() {
        let dir = TempDir::new("partial");
        tree(&dir.0);
        let roots = [CrawlRoot {
            path: dir.0.clone(),
            name: "R:".into(),
        }];
        let mut partials = 0;
        let options = CrawlOptions {
            partial_every: Some(Duration::ZERO),
            ..CrawlOptions::default()
        };
        let c = crawl(
            &roots,
            &options,
            &CrawlProgress::default(),
            &AtomicBool::new(false),
            |s| {
                assert!(!s.is_empty());
                partials += 1;
            },
        )
        .unwrap();
        assert!(partials >= 1);
        assert_eq!(c.store.len(), 11);
    }

    #[test]
    fn drive_roots_use_everythings_names() {
        let r = CrawlRoot::drive('c');
        assert_eq!(r.name, "C:");
        assert_eq!(r.path, PathBuf::from("C:\\"));
    }

    #[test]
    fn filetime_of_the_unix_epoch() {
        assert_eq!(filetime(std::time::UNIX_EPOCH), 116_444_736_000_000_000);
        assert_eq!(
            filetime(std::time::UNIX_EPOCH + Duration::from_secs(1)),
            116_444_736_010_000_000
        );
    }
}
