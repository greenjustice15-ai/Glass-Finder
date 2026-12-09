//! The app's engine side, free of Tauri so it builds and is tested on every
//! platform: the current index, search-as-you-type, sorted result views and
//! row windows, and indexing with the folder crawler.
//!
//! - The index is an immutable [`Index`] (store plus sort data) behind an
//!   `Arc`. Indexing builds a new one and swaps it in; searches running on
//!   the old one finish on it.
//! - Searches are serialised by the session lock. A new search first bumps
//!   the [`SearchEpoch`], so the one still running stops within a chunk and
//!   returns `Cancelled`. The [`Searcher`] refines the previous results when
//!   it can (`repor` → `report`).
//! - A finished search becomes a [`View`] with a new id. The UI asks for row
//!   windows of that view by id; a stale id gets an empty, `stale` answer.
//! - After the index changes (a partial store during the first crawl, the
//!   finished crawl, a rebuild) the last search runs again on the new index
//!   and the shell sends the reply as `results_changed`.
//! - With a snapshot path, the first indexing loads the saved index (M1.7)
//!   and installs it before crawling; the crawl then refreshes it in the
//!   background and every finished crawl is saved again.
//! - With a [`VolumeSource`] (the service, M1.6) that serves every root
//!   drive, indexing reads the volumes' MFTs through it instead of crawling
//!   and then follows their USN journals: changes are applied to a writable
//!   copy of the store, which is published (cloned, sorted, swapped in) at
//!   most once a second while changes come in.

use gf_engine::index::snapshot::{self, VolumeRecord};
use gf_engine::index::store::{ColumnConfig, EntryId, Store};
use gf_engine::query::{Query, SearchEpoch, SearchOptions, SearchOutcome, Searcher};
use gf_engine::results::{Row, SortColumn, SortIndex, SortedResults};
use gf_engine::source::crawler::{CrawlOptions, CrawlProgress, CrawlRoot, crawl};
use gf_engine::source::ntfs::entries::{
    ApplyStats, NtfsBuilder, RecordChange, RecordState, VolumeMap,
};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::{Duration, Instant, SystemTime};

/// FILETIME of 1970-01-01 (100 ns ticks since 1601).
const UNIX_EPOCH_FILETIME: u64 = 116_444_736_000_000_000;

/// How often live changes are published at most.
const PUBLISH_EVERY: Duration = Duration::from_secs(1);

/// Live changes wait while the user typed a search more recently than this,
/// so publishing (a sort of the whole index) does not slow typing down.
const QUIET_AFTER_TYPING: Duration = Duration::from_millis(1500);

/// Where a scan left a volume's journal: following from here gives every
/// change since the scan began.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct JournalStart {
    /// The journal's id; 0 when the volume has none (no live updates).
    pub journal_id: u64,
    /// The USN to follow from.
    pub next_usn: i64,
}

/// How following a volume ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FollowEnd {
    /// The callback asked to stop.
    Stopped,
    /// The journal no longer holds the position: the volume must be read
    /// again.
    JournalGone,
    /// The source went away (the service stopped).
    Closed,
}

/// NTFS volumes read through someone with the rights to: the service
/// (Windows) or a fake (tests).
pub trait VolumeSource: Send + Sync {
    /// Drive letters (`b'C'`) it can scan and follow; empty when it is not
    /// available.
    fn letters(&self) -> Vec<u8>;

    /// Reads a volume's MFT, handing each batch of records to `on_batch`.
    ///
    /// # Errors
    ///
    /// A text for the log.
    fn scan(
        &self,
        letter: u8,
        on_batch: &mut dyn FnMut(Vec<RecordState>),
    ) -> Result<JournalStart, String>;

    /// Follows a volume's journal from `start`, handing each batch of
    /// changes and the USN after it to `on_changes` until it returns false.
    ///
    /// # Errors
    ///
    /// A text for the log.
    fn follow(
        &self,
        letter: u8,
        start: JournalStart,
        on_changes: &mut dyn FnMut(i64, Vec<RecordChange>) -> bool,
    ) -> Result<FollowEnd, String>;
}

/// The drive letter of a root named like `C:`.
fn drive_letter(root: &CrawlRoot) -> Option<u8> {
    match root.name.as_bytes() {
        [l, b':'] if l.is_ascii_alphabetic() => Some(l.to_ascii_uppercase()),
        _ => None,
    }
}

/// The writable index that live changes go to.
struct Live {
    /// The indexing run it belongs to.
    id: u64,
    store: Store,
    maps: Vec<VolumeMap>,
    /// Changed since it was last published.
    dirty: bool,
    /// Entries were added, deleted, renamed or moved since then.
    structural: bool,
    /// Sort data of the last published copy.
    sort: Option<SortIndex>,
    /// Volumes still followed.
    following: usize,
    /// What the changes did so far.
    stats: ApplyStats,
}

impl std::fmt::Debug for Live {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Live")
            .field("id", &self.id)
            .field("entries", &self.store.len())
            .field("dirty", &self.dirty)
            .field("following", &self.following)
            .field("stats", &self.stats)
            .finish()
    }
}

type Notify = Arc<dyn Fn(Notice) + Send + Sync>;

/// A searchable index: the store and its sort data.
#[derive(Debug)]
pub struct Index {
    /// The entries.
    pub store: Store,
    /// Name and path order of the entries.
    pub sort: SortIndex,
    /// True while the crawl that produced it is still running.
    pub partial: bool,
    /// When it was saved (milliseconds since 1970), if it was loaded from the
    /// snapshot rather than crawled in this run.
    pub saved_ms: Option<i64>,
}

/// A sorted search result the UI reads rows from.
#[derive(Debug)]
pub struct View {
    /// Increases with every finished search.
    pub id: u64,
    /// The index the results belong to.
    pub index: Arc<Index>,
    /// The sorted results.
    pub results: SortedResults,
}

/// Sort columns as the UI names them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SortKey {
    /// Name.
    #[default]
    Name,
    /// Folder path, then name.
    Path,
    /// Size.
    Size,
    /// Date modified.
    DateModified,
}

impl From<SortKey> for SortColumn {
    fn from(k: SortKey) -> Self {
        match k {
            SortKey::Name => Self::Name,
            SortKey::Path => Self::Path,
            SortKey::Size => Self::Size,
            SortKey::DateModified => Self::DateModified,
        }
    }
}

/// The `search` command's argument.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SearchRequest {
    /// The search text (Everything syntax).
    pub text: String,
    /// Sort column.
    pub sort: SortKey,
    /// Descending order.
    pub descending: bool,
    /// Search > Match Case.
    pub match_case: bool,
    /// Search > Match Whole Word.
    pub match_whole_word: bool,
    /// Search > Match Path.
    pub match_path: bool,
    /// Search > Match Diacritics.
    pub match_diacritics: bool,
}

impl SearchRequest {
    fn options(&self) -> SearchOptions {
        SearchOptions {
            match_case: self.match_case,
            match_whole_word: self.match_whole_word,
            match_path: self.match_path,
            match_diacritics: self.match_diacritics,
            ..SearchOptions::DEFAULT
        }
    }
}

/// What a search answers (also the `results_changed` payload).
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchReply {
    /// The new view's id; 0 when cancelled or when there is no index yet.
    pub view_id: u64,
    /// Number of results.
    pub count: u64,
    /// A newer search started first; ignore this reply.
    pub cancelled: bool,
    /// Evaluated over the previous results only.
    pub refined: bool,
    /// Milliseconds spent searching.
    pub search_ms: f64,
    /// Milliseconds spent sorting.
    pub sort_ms: f64,
    /// The request this answers.
    pub request: SearchRequest,
}

/// One row as the UI shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RowDto {
    /// Name.
    pub name: String,
    /// Folder path (empty for a drive).
    pub path: String,
    /// True for folders.
    pub folder: bool,
    /// Size in bytes (folders: total of the files below); `None` if unknown.
    pub size: Option<u64>,
    /// Date modified in milliseconds since 1970 (UTC); `None` if unknown.
    pub modified: Option<i64>,
}

impl From<Row> for RowDto {
    fn from(r: Row) -> Self {
        Self {
            name: r.name,
            path: r.path,
            folder: r.folder,
            size: r.size,
            modified: r.date_modified.map(filetime_to_unix_ms),
        }
    }
}

/// The `get_rows` answer.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RowsReply {
    /// The view the rows belong to.
    pub view_id: u64,
    /// Row number of the first row.
    pub start: u64,
    /// The rows.
    pub rows: Vec<RowDto>,
    /// The view is not the current one any more; no rows.
    pub stale: bool,
}

/// Indexing state for the status bar (`get_status`, `index_status`).
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexStatus {
    /// `"empty"` (nothing yet), `"indexing"` or `"ready"`.
    pub state: &'static str,
    /// Entries found by the running or last crawl.
    pub found: u64,
    /// Folders listed by it.
    pub folders: u64,
    /// Folders it could not list.
    pub errors: u64,
    /// Milliseconds since it started, or what it took.
    pub elapsed_ms: u64,
    /// Entries in the searchable index.
    pub indexed: u64,
    /// The searchable index is from a crawl still running.
    pub partial: bool,
    /// What is indexed, for example `["C:", "D:"]`.
    pub roots: Vec<String>,
    /// Heap bytes of the store and its sort data.
    pub index_bytes: u64,
    /// This process's working set, if known.
    pub working_set: Option<u64>,
    /// This process's private bytes, if known.
    pub private_bytes: Option<u64>,
    /// The searchable index was loaded from the snapshot saved at this time
    /// (milliseconds since 1970) and the crawl has not replaced it yet.
    pub snapshot_saved_ms: Option<i64>,
    /// How long loading the snapshot took, if it was loaded.
    pub snapshot_load_ms: Option<u64>,
    /// How the index was read: `"crawl"` or `"service"` (the MFT).
    pub source: &'static str,
    /// Volumes whose changes are followed live.
    pub live_volumes: u64,
    /// Entries added, renamed, moved, updated or deleted by live changes.
    pub live_changes: u64,
}

/// Something the shell should pass on to the UI.
#[derive(Clone, Debug)]
pub enum Notice {
    /// The index changed and the last search ran again.
    ResultsChanged(SearchReply),
    /// Indexing started, finished or installed a partial index.
    Status(IndexStatus),
}

#[derive(Debug, Default)]
struct Crawling {
    /// Id of the crawl allowed to install its index.
    current: u64,
    running: bool,
    started: Option<Instant>,
    elapsed: Duration,
    progress: Arc<CrawlProgress>,
    cancel: Arc<AtomicBool>,
    roots: Vec<String>,
    snapshot_load: Option<Duration>,
    /// Records read through the volume source by the running scan.
    scanned: Arc<AtomicU64>,
    /// The running or last indexing read the MFT through the source.
    from_service: bool,
}

#[derive(Debug, Default)]
struct Session {
    searcher: Searcher,
    last: Option<SearchRequest>,
}

/// The engine state of one app instance.
#[derive(Debug, Default)]
pub struct Core {
    index: RwLock<Option<Arc<Index>>>,
    session: Mutex<Session>,
    epoch: SearchEpoch,
    view: RwLock<Option<Arc<View>>>,
    next_view: AtomicU64,
    crawling: Mutex<Crawling>,
    /// Serialises saves: two threads must not write the same temporary file.
    saving: Mutex<()>,
    /// Where the index is saved; `None` keeps it in memory only.
    snapshot: Option<PathBuf>,
    /// Reads NTFS volumes instead of crawling them, when it can.
    source: Option<Arc<dyn VolumeSource>>,
    /// The writable index followed live, if any.
    live: Mutex<Option<Live>>,
    /// When the UI last asked for a search (not counting reruns).
    last_typed: Mutex<Option<Instant>>,
}

impl std::fmt::Debug for dyn VolumeSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("VolumeSource")
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Core {
    /// An empty core: no index, no view.
    pub fn new() -> Self {
        Self::default()
    }

    /// An empty core that loads its first index from, and saves every
    /// finished crawl to, the snapshot at `path`.
    pub fn with_snapshot(path: PathBuf) -> Self {
        Self {
            snapshot: Some(path),
            ..Self::default()
        }
    }

    /// Reads NTFS volumes through `source` when it serves every root.
    #[must_use]
    pub fn with_volume_source(mut self, source: Arc<dyn VolumeSource>) -> Self {
        self.source = Some(source);
        self
    }

    /// The current index, if any.
    pub fn index(&self) -> Option<Arc<Index>> {
        self.index
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The current view, if any.
    pub fn view(&self) -> Option<Arc<View>> {
        self.view
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Runs a search and makes its sorted results the current view. Blocks
    /// for the search; call it off the UI thread. Cancels the search still
    /// running, if any.
    pub fn search(&self, request: &SearchRequest) -> SearchReply {
        *lock(&self.last_typed) = Some(Instant::now());
        self.run_search(request)
    }

    fn run_search(&self, request: &SearchRequest) -> SearchReply {
        self.epoch.cancel_all();
        let token = self.epoch.begin();
        let mut session = lock(&self.session);
        session.last = Some(request.clone());
        let mut reply = SearchReply {
            request: request.clone(),
            ..SearchReply::default()
        };
        if token.is_cancelled() {
            reply.cancelled = true;
            return reply;
        }
        let Some(index) = self.index() else {
            return reply;
        };
        let column = SortColumn::from(request.sort);
        let start = Instant::now();
        let results = if request.text.trim().is_empty() {
            session.searcher.clear();
            reply.search_ms = 0.0;
            let sorted =
                SortedResults::everything(&index.store, &index.sort, column, request.descending);
            reply.sort_ms = ms(start.elapsed());
            sorted
        } else {
            let query = Query::parse(&request.text, &request.options());
            match session.searcher.search(&index.store, query, &token) {
                SearchOutcome::Cancelled => {
                    reply.cancelled = true;
                    return reply;
                }
                SearchOutcome::Complete { results, refined } => {
                    reply.refined = refined;
                    reply.search_ms = ms(start.elapsed());
                    let t = Instant::now();
                    let sorted = SortedResults::new(
                        &index.store,
                        &index.sort,
                        &results,
                        column,
                        request.descending,
                    );
                    reply.sort_ms = ms(t.elapsed());
                    sorted
                }
            }
        };
        if token.is_cancelled() {
            reply.cancelled = true;
            return reply;
        }
        let id = self.next_view.fetch_add(1, Ordering::Relaxed) + 1;
        reply.view_id = id;
        reply.count = results.len() as u64;
        *self.view.write().unwrap_or_else(PoisonError::into_inner) =
            Some(Arc::new(View { id, index, results }));
        reply
    }

    /// Runs the last search again (after the index changed).
    pub fn rerun(&self) -> Option<SearchReply> {
        let last = lock(&self.session).last.clone()?;
        Some(self.run_search(&last))
    }

    /// Up to `count` rows of view `view_id` from row `start`.
    pub fn rows(&self, view_id: u64, start: u64, count: u64) -> RowsReply {
        let count = count.min(1000) as usize;
        match self.view() {
            Some(v) if v.id == view_id => RowsReply {
                view_id,
                start,
                rows: v
                    .results
                    .rows(&v.index.store, start as usize, count)
                    .into_iter()
                    .map(RowDto::from)
                    .collect(),
                stale: false,
            },
            _ => RowsReply {
                view_id,
                start,
                rows: Vec::new(),
                stale: true,
            },
        }
    }

    /// The full path of row `row` of view `view_id`, as Explorer takes it
    /// (`C:\` for a drive). `None` for a stale view or a row past the end.
    pub fn full_path(&self, view_id: u64, row: u64) -> Option<String> {
        let v = self.view().filter(|v| v.id == view_id)?;
        let id: EntryId = v.results.id_at(row as usize)?;
        let mut path = v.index.store.full_path(id);
        if v.index.store.is_root(id) && path.ends_with(':') {
            path.push('\\');
        }
        Some(path)
    }

    /// Makes `store` the searchable index.
    pub fn install(&self, store: Store, partial: bool) {
        let sort = SortIndex::build(&store);
        self.install_index(Index {
            store,
            sort,
            partial,
            saved_ms: None,
        });
    }

    fn install_index(&self, index: Index) {
        *self.index.write().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(index));
    }

    /// Loads the snapshot (or its backup) and installs it. False when there
    /// is no snapshot path or nothing loadable; the reason goes to stderr.
    pub fn restore(&self) -> bool {
        let Some(path) = &self.snapshot else {
            return false;
        };
        let start = Instant::now();
        match snapshot::load_or_backup(path) {
            Ok((snap, _from_backup)) => {
                let sort = snap.sort.unwrap_or_else(|| SortIndex::build(&snap.store));
                lock(&self.crawling).snapshot_load = Some(start.elapsed());
                self.install_index(Index {
                    store: snap.store,
                    sort,
                    partial: false,
                    saved_ms: Some(filetime_to_unix_ms(snap.saved)),
                });
                true
            }
            Err(e) => {
                eprintln!(
                    "Glass Finder: no saved index loaded ({}): {e}",
                    path.display()
                );
                false
            }
        }
    }

    /// Saves the current index to the snapshot path, if there is one and the
    /// index is a finished crawl. Returns the file size.
    pub fn save(&self, roots: &[CrawlRoot]) -> Option<u64> {
        let now = gf_engine::source::crawler::filetime(SystemTime::now());
        let volumes: Vec<VolumeRecord> = roots
            .iter()
            .map(|r| VolumeRecord {
                name: r.name.clone(),
                path: r.path.to_string_lossy().into_owned(),
                last_scan: now,
                ..VolumeRecord::default()
            })
            .collect();
        self.save_volumes(&volumes)
    }

    /// [`Core::save`] with the volume records given.
    fn save_volumes(&self, volumes: &[VolumeRecord]) -> Option<u64> {
        let path = self.snapshot.as_ref()?;
        let index = self
            .index()
            .filter(|i| !i.partial && i.saved_ms.is_none())?;
        let _one_at_a_time = lock(&self.saving);
        match snapshot::save(path, &index.store, Some(&index.sort), volumes) {
            Ok(bytes) => Some(bytes),
            Err(e) => {
                eprintln!(
                    "Glass Finder: saving the index to {} failed: {e}",
                    path.display()
                );
                None
            }
        }
    }

    /// The indexing state.
    pub fn status(&self) -> IndexStatus {
        let c = lock(&self.crawling);
        let index = self.index();
        let memory = gf_winapp::process_memory();
        let state = if c.running {
            "indexing"
        } else if index.is_some() {
            "ready"
        } else {
            "empty"
        };
        let (live_volumes, live_changes) = lock(&self.live).as_ref().map_or((0, 0), |l| {
            let s = l.stats;
            (
                l.following as u64,
                s.inserted + s.renamed + s.moved + s.updated + s.deleted,
            )
        });
        IndexStatus {
            state,
            found: c.progress.entries().max(c.scanned.load(Ordering::Relaxed)),
            folders: c.progress.folders_listed(),
            errors: c.progress.errors(),
            elapsed_ms: c
                .started
                .filter(|_| c.running)
                .map_or(c.elapsed, |s| s.elapsed())
                .as_millis() as u64,
            indexed: index.as_ref().map_or(0, |i| i.store.live_count() as u64),
            partial: index.as_ref().is_some_and(|i| i.partial),
            roots: c.roots.clone(),
            index_bytes: index.as_ref().map_or(0, |i| {
                (i.store.heap_bytes().total() + i.sort.heap_bytes()) as u64
            }),
            working_set: memory.map(|m| m.0),
            private_bytes: memory.map(|m| m.1),
            snapshot_saved_ms: index.as_ref().and_then(|i| i.saved_ms),
            snapshot_load_ms: c.snapshot_load.map(|d| d.as_millis() as u64),
            source: if c.from_service { "service" } else { "crawl" },
            live_volumes,
            live_changes,
        }
    }

    /// True while a crawl runs.
    pub fn is_indexing(&self) -> bool {
        lock(&self.crawling).running
    }

    /// Indexes `roots` on a thread of its own, installs the result and saves
    /// it, cancelling an indexing run still going (and the live following of
    /// the last one). With a volume source that serves every root drive, the
    /// MFTs are read through it and their changes followed afterwards;
    /// otherwise the roots are crawled. With `first`, the index the app
    /// starts with: the snapshot is loaded and installed first, and when
    /// there is none, stores of what was found so far are installed while a
    /// crawl runs. `notify` hears about every change.
    pub fn start_indexing(
        self: &Arc<Self>,
        roots: Vec<CrawlRoot>,
        first: bool,
        notify: impl Fn(Notice) + Send + Sync + 'static,
    ) {
        self.start_indexing_with(roots, first, Arc::new(notify));
    }

    fn start_indexing_with(self: &Arc<Self>, roots: Vec<CrawlRoot>, first: bool, notify: Notify) {
        // Followers and the publisher of the last run stop when they see it
        // gone.
        *lock(&self.live) = None;
        let (id, progress, cancel) = {
            let mut c = lock(&self.crawling);
            c.cancel.store(true, Ordering::Relaxed);
            c.current += 1;
            c.running = true;
            c.started = Some(Instant::now());
            c.progress = Arc::new(CrawlProgress::default());
            c.scanned = Arc::new(AtomicU64::new(0));
            c.cancel = Arc::new(AtomicBool::new(false));
            c.roots = roots.iter().map(|r| r.name.clone()).collect();
            (c.current, c.progress.clone(), c.cancel.clone())
        };
        notify(Notice::Status(self.status()));
        let core = self.clone();
        std::thread::Builder::new()
            .name("gf-indexer".into())
            .spawn(move || {
                let restored = first && core.restore();
                if restored {
                    core.announce(&*notify);
                }
                if core.index_from_source(id, &roots, &notify) {
                    return;
                }
                let partials = first && !restored;
                let options = CrawlOptions {
                    partial_every: partials.then_some(Duration::from_millis(750)),
                    ..CrawlOptions::default()
                };
                let done = crawl(&roots, &options, &progress, &cancel, |store| {
                    if core.is_current(id) {
                        core.install(store, true);
                        core.announce(&*notify);
                    }
                });
                if let Ok(done) = done
                    && core.is_current(id)
                {
                    core.install(done.store, false);
                    core.finish_run(done.elapsed, false);
                    core.announce(&*notify);
                    core.save(&roots);
                }
            })
            .expect("start the indexing thread");
    }

    fn is_current(&self, id: u64) -> bool {
        lock(&self.crawling).current == id
    }

    fn finish_run(&self, elapsed: Duration, from_service: bool) {
        let mut c = lock(&self.crawling);
        c.running = false;
        c.elapsed = elapsed;
        c.from_service = from_service;
    }

    /// Reads the roots through the volume source and follows them. False
    /// when the source cannot serve every root (or a scan fails): then the
    /// caller crawls.
    fn index_from_source(self: &Arc<Self>, id: u64, roots: &[CrawlRoot], notify: &Notify) -> bool {
        let Some(source) = self.source.clone() else {
            return false;
        };
        let available = source.letters();
        let letters: Option<Vec<u8>> = roots
            .iter()
            .map(|r| drive_letter(r).filter(|l| available.contains(l)))
            .collect();
        let Some(letters) = letters.filter(|l| !l.is_empty()) else {
            return false;
        };
        let start = Instant::now();
        let scanned = lock(&self.crawling).scanned.clone();
        let mut builder = NtfsBuilder::new(ColumnConfig::DEFAULT, 1 << 20);
        let mut starts = Vec::with_capacity(letters.len());
        for (root, &letter) in roots.iter().zip(&letters) {
            let volume = builder.add_volume(&root.name);
            let r = source.scan(letter, &mut |batch| {
                scanned.fetch_add(batch.len() as u64, Ordering::Relaxed);
                for s in &batch {
                    builder.add(volume, s);
                }
            });
            match r {
                Ok(s) => starts.push(s),
                Err(e) => {
                    eprintln!(
                        "Glass Finder: reading {} through the service failed ({e}); crawling instead",
                        root.name
                    );
                    return false;
                }
            }
            if !self.is_current(id) {
                return true;
            }
        }
        let built = builder.finish();
        if !self.is_current(id) {
            return true;
        }
        let sort = SortIndex::build(&built.store);
        self.install_index(Index {
            store: built.store.clone(),
            sort: sort.clone(),
            partial: false,
            saved_ms: None,
        });
        self.finish_run(start.elapsed(), true);
        let now = gf_engine::source::crawler::filetime(SystemTime::now());
        let volumes: Vec<VolumeRecord> = roots
            .iter()
            .zip(&starts)
            .map(|(r, s)| VolumeRecord {
                name: r.name.clone(),
                path: r.path.to_string_lossy().into_owned(),
                file_system: "NTFS".into(),
                usn_journal_id: s.journal_id,
                checkpoint_usn: s.next_usn,
                last_scan: now,
                ..VolumeRecord::default()
            })
            .collect();
        let followed: Vec<(usize, u8, JournalStart)> = letters
            .iter()
            .zip(&starts)
            .enumerate()
            .filter(|(_, (_, s))| s.journal_id != 0)
            .map(|(v, (&l, &s))| (v, l, s))
            .collect();
        *lock(&self.live) = Some(Live {
            id,
            store: built.store,
            maps: built.maps,
            dirty: false,
            structural: false,
            sort: Some(sort),
            following: followed.len(),
            stats: ApplyStats::default(),
        });
        self.announce(&**notify);
        self.save_volumes(&volumes);
        for (volume, letter, start) in followed {
            self.spawn_follower(
                id,
                roots.to_vec(),
                volume,
                letter,
                start,
                source.clone(),
                notify.clone(),
            );
        }
        self.spawn_publisher(id, notify.clone());
        true
    }

    /// Follows one volume, applying its changes to the live store.
    #[allow(clippy::too_many_arguments, reason = "one thread's whole setup")]
    fn spawn_follower(
        self: &Arc<Self>,
        id: u64,
        roots: Vec<CrawlRoot>,
        volume: usize,
        letter: u8,
        start: JournalStart,
        source: Arc<dyn VolumeSource>,
        notify: Notify,
    ) {
        let core = self.clone();
        let spawned = std::thread::Builder::new()
            .name(format!("gf-follow-{}", char::from(letter)))
            .spawn(move || {
                let end = source.follow(letter, start, &mut |_usn, changes| {
                    let mut live = lock(&core.live);
                    let Some(l) = live.as_mut().filter(|l| l.id == id) else {
                        return false;
                    };
                    let mut stats = ApplyStats::default();
                    for c in &changes {
                        l.maps[volume].apply(&mut l.store, c, &mut stats);
                    }
                    l.dirty |= stats.changed();
                    l.structural |= stats.inserted + stats.renamed + stats.moved + stats.deleted > 0;
                    add_stats(&mut l.stats, &stats);
                    true
                });
                if let Some(l) = lock(&core.live).as_mut().filter(|l| l.id == id) {
                    l.following = l.following.saturating_sub(1);
                }
                if !core.is_current(id) {
                    return;
                }
                match end {
                    Ok(FollowEnd::JournalGone) => {
                        eprintln!(
                            "Glass Finder: the USN journal of {}: moved past the index; reading the volumes again",
                            char::from(letter)
                        );
                        core.start_indexing_with(roots, false, notify);
                    }
                    Ok(_) => notify(Notice::Status(core.status())),
                    Err(e) => {
                        eprintln!(
                            "Glass Finder: following {}: stopped ({e})",
                            char::from(letter)
                        );
                        notify(Notice::Status(core.status()));
                    }
                }
            });
        if let Err(e) = spawned {
            eprintln!(
                "Glass Finder: no thread to follow {}: {e}",
                char::from(letter)
            );
        }
    }

    /// Publishes the live store at most once per [`PUBLISH_EVERY`] while it
    /// changes, until another indexing run starts or nothing is followed.
    fn spawn_publisher(self: &Arc<Self>, id: u64, notify: Notify) {
        let core = self.clone();
        let spawned = std::thread::Builder::new()
            .name("gf-publish".into())
            .spawn(move || {
                let mut wait = PUBLISH_EVERY;
                loop {
                    std::thread::sleep(wait);
                    let typing =
                        lock(&core.last_typed).is_some_and(|t| t.elapsed() < QUIET_AFTER_TYPING);
                    let started = Instant::now();
                    let (store, sort) = {
                        let mut live = lock(&core.live);
                        let Some(l) = live.as_mut().filter(|l| l.id == id) else {
                            return;
                        };
                        if !l.dirty {
                            if l.following == 0 {
                                return;
                            }
                            continue;
                        }
                        if typing {
                            continue;
                        }
                        l.dirty = false;
                        // Only sizes, dates or attributes changed: the name
                        // and path order still hold.
                        let sort = if l.structural {
                            None
                        } else {
                            l.sort.as_ref().and_then(|s| s.carried_over(&l.store))
                        };
                        l.structural = false;
                        // Reclaim deleted ids once they are an eighth of all.
                        let dead = l.store.len() - l.store.live_count();
                        if sort.is_none() && dead > 1024 && dead * 8 > l.store.len() {
                            let ids = l.store.compact();
                            for m in &mut l.maps {
                                m.remap(&ids);
                            }
                        }
                        (l.store.clone(), sort)
                    };
                    let sort = sort.unwrap_or_else(|| SortIndex::build(&store));
                    if let Some(l) = lock(&core.live).as_mut().filter(|l| l.id == id) {
                        // Still valid if the writer changed meanwhile: then
                        // it is dirty and checked again next time.
                        l.sort = Some(sort.clone());
                    }
                    if !core.is_current(id) {
                        return;
                    }
                    core.install_index(Index {
                        store,
                        sort,
                        partial: false,
                        saved_ms: None,
                    });
                    core.announce(&*notify);
                    // Publishing at most a fifth of the time.
                    wait = PUBLISH_EVERY.max(started.elapsed() * 4);
                }
            });
        if let Err(e) = spawned {
            eprintln!("Glass Finder: no thread to publish live changes: {e}");
        }
    }

    fn announce(&self, notify: &dyn Fn(Notice)) {
        if let Some(reply) = self.rerun() {
            notify(Notice::ResultsChanged(reply));
        }
        notify(Notice::Status(self.status()));
    }
}

fn add_stats(total: &mut ApplyStats, s: &ApplyStats) {
    total.inserted += s.inserted;
    total.renamed += s.renamed;
    total.moved += s.moved;
    total.updated += s.updated;
    total.deleted += s.deleted;
    total.unresolved += s.unresolved;
    total.ignored += s.ignored;
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1e3
}

/// Milliseconds since 1970 of a FILETIME.
pub fn filetime_to_unix_ms(ft: u64) -> i64 {
    (ft as i64 - UNIX_EPOCH_FILETIME as i64).div_euclid(10_000)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::mpsc;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let p = std::env::temp_dir().join(format!("gf-app-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&p);
            for d in ["docs/reports", "music"] {
                std::fs::create_dir_all(p.join(d)).unwrap();
            }
            for (f, n) in [
                ("docs/reports/report-2026.pdf", 100),
                ("docs/reports/Report-2025.pdf", 50),
                ("docs/notes.txt", 10),
                ("music/song.mp3", 1000),
            ] {
                std::fs::write(p.join(f), vec![0u8; n]).unwrap();
            }
            Self(p)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn indexed(tag: &str) -> (TempDir, Arc<Core>) {
        let dir = TempDir::new(tag);
        let core = Arc::new(Core::new());
        let (tx, rx) = mpsc::channel();
        let roots = vec![CrawlRoot {
            path: dir.0.clone(),
            name: "T:".into(),
        }];
        core.start_indexing(roots, false, move |n| {
            if let Notice::Status(s) = n
                && s.state == "ready"
            {
                let _ = tx.send(());
            }
        });
        rx.recv_timeout(Duration::from_secs(20)).unwrap();
        (dir, core)
    }

    fn request(text: &str, sort: SortKey, descending: bool) -> SearchRequest {
        SearchRequest {
            text: text.into(),
            sort,
            descending,
            ..SearchRequest::default()
        }
    }

    #[test]
    fn search_before_any_index_is_empty() {
        let core = Core::new();
        let r = core.search(&request("x", SortKey::Name, false));
        assert_eq!((r.view_id, r.count, r.cancelled), (0, 0, false));
        assert_eq!(core.status().state, "empty");
    }

    #[test]
    fn indexes_searches_sorts_and_serves_rows() {
        let (_dir, core) = indexed("search");
        let s = core.status();
        assert_eq!(s.state, "ready");
        assert_eq!(s.indexed, 8);
        assert_eq!(s.roots, ["T:"]);

        let r = core.search(&request("report", SortKey::Size, true));
        assert_eq!(r.count, 3);
        let rows = core.rows(r.view_id, 0, 10);
        assert!(!rows.stale);
        let names: Vec<&str> = rows.rows.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["reports", "report-2026.pdf", "Report-2025.pdf"]);
        assert_eq!(rows.rows[1].path, "T:\\docs\\reports");
        assert_eq!(rows.rows[1].size, Some(100));
        assert!(rows.rows[1].modified.unwrap() > 1_600_000_000_000);
        assert_eq!(
            core.full_path(r.view_id, 1).unwrap(),
            "T:\\docs\\reports\\report-2026.pdf"
        );

        // Typing on refines the previous results.
        let r2 = core.search(&request("report-", SortKey::Name, false));
        assert!(r2.refined);
        assert_eq!(r2.count, 2);
        assert!(core.rows(r.view_id, 0, 10).stale);

        // The empty search lists everything; a drive's full path ends in `\`.
        let all = core.search(&request("", SortKey::Path, false));
        assert_eq!(all.count, 8);
        assert_eq!(core.full_path(all.view_id, 0).unwrap(), "T:\\");
        assert_eq!(core.full_path(all.view_id, 99), None);
    }

    #[test]
    fn saves_each_crawl_and_starts_from_the_saved_index() {
        let dir = TempDir::new("snapshot");
        let file =
            std::env::temp_dir().join(format!("gf-app-snapshot-{}.gfdb", std::process::id()));
        let backup = gf_engine::index::snapshot::backup_path(&file);
        let _ = std::fs::remove_file(&file);
        let _ = std::fs::remove_file(&backup);
        let roots = || {
            vec![CrawlRoot {
                path: dir.0.clone(),
                name: "T:".into(),
            }]
        };
        let run = |core: &Arc<Core>, first: bool| {
            let (tx, rx) = mpsc::channel();
            core.start_indexing(roots(), first, move |n| {
                if let Notice::Status(s) = n
                    && s.state == "ready"
                {
                    let _ = tx.send(());
                }
            });
            rx.recv_timeout(Duration::from_secs(20)).unwrap();
        };

        // No saved index yet: the first start crawls, then saves.
        let core = Arc::new(Core::with_snapshot(file.clone()));
        run(&core, true);
        assert_eq!(core.status().snapshot_saved_ms, None);
        let deadline = Instant::now() + Duration::from_secs(20);
        while !file.exists() {
            assert!(Instant::now() < deadline, "snapshot not saved");
            std::thread::sleep(Duration::from_millis(20));
        }

        // The next start shows the saved index at once.
        let core = Core::with_snapshot(file.clone());
        assert!(core.restore());
        let s = core.status();
        assert_eq!(s.indexed, 8);
        assert!(s.snapshot_saved_ms.unwrap() > 1_600_000_000_000);
        assert!(s.snapshot_load_ms.is_some());
        assert_eq!(
            core.search(&request("report", SortKey::Name, false)).count,
            3
        );
        // Nothing new to save until a crawl replaces it.
        assert_eq!(core.save(&roots()), None);
        let core = Arc::new(core);
        run(&core, false);
        assert_eq!(core.status().snapshot_saved_ms, None);
        assert!(core.save(&roots()).is_some());
        assert!(backup.exists());

        assert!(!Core::new().restore());
        std::fs::write(&file, b"damaged").unwrap();
        std::fs::write(&backup, b"damaged").unwrap();
        assert!(!Core::with_snapshot(file.clone()).restore());
        let _ = std::fs::remove_file(&file);
        let _ = std::fs::remove_file(&backup);
    }

    #[test]
    fn options_reach_the_query() {
        let (_dir, core) = indexed("options");
        let mut req = request("Report", SortKey::Name, false);
        req.match_case = true;
        assert_eq!(core.search(&req).count, 1);
        let mut req = request("docs mp3", SortKey::Name, false);
        assert_eq!(core.search(&req).count, 0);
        req.match_path = true;
        assert_eq!(core.search(&req).count, 0);
        req.text = "music mp3".into();
        assert_eq!(core.search(&req).count, 1);
    }

    #[test]
    fn requests_parse_from_the_ui_json_shape() {
        let r: SearchRequest = serde_json::from_str(
            r#"{"text":"a","sort":"dateModified","descending":true,"matchCase":true}"#,
        )
        .unwrap();
        assert_eq!(r.sort, SortKey::DateModified);
        assert!(r.descending && r.match_case && !r.match_path);
    }

    #[test]
    fn replies_use_camel_case() {
        let json = serde_json::to_string(&SearchReply::default()).unwrap();
        assert!(json.contains("\"viewId\":0"), "{json}");
        assert!(json.contains("\"searchMs\""), "{json}");
    }

    #[test]
    fn filetimes_become_unix_milliseconds() {
        assert_eq!(filetime_to_unix_ms(UNIX_EPOCH_FILETIME), 0);
        assert_eq!(filetime_to_unix_ms(UNIX_EPOCH_FILETIME + 10_000), 1);
        assert_eq!(filetime_to_unix_ms(UNIX_EPOCH_FILETIME - 10_000), -1);
    }

    // ----- a volume source (the service) ----------------------------------------------

    use gf_engine::index::store::{Meta, NameBuf};
    use gf_engine::source::ntfs::FileReference;
    use gf_engine::source::ntfs::entries::LinkName;

    fn fref(record: u64, sequence: u16) -> FileReference {
        FileReference { record, sequence }
    }

    fn rec(record: u64, folder: bool, parent: u64, name: &str, size: u64) -> RecordState {
        RecordState {
            record,
            sequence: 1,
            folder,
            meta: Meta {
                size,
                date_modified: UNIX_EPOCH_FILETIME,
                date_created: UNIX_EPOCH_FILETIME,
                date_accessed: UNIX_EPOCH_FILETIME,
                attributes: if folder { 0x10 } else { 0x20 },
            },
            names: if name.is_empty() {
                Vec::new()
            } else {
                vec![LinkName {
                    parent: fref(parent, if parent == 5 { 5 } else { 1 }),
                    name: NameBuf::new(name).unwrap(),
                }]
            },
        }
    }

    struct FakeSource {
        changes: Mutex<Option<mpsc::Receiver<Vec<RecordChange>>>>,
    }

    impl VolumeSource for FakeSource {
        fn letters(&self) -> Vec<u8> {
            vec![b'T']
        }

        fn scan(
            &self,
            letter: u8,
            on_batch: &mut dyn FnMut(Vec<RecordState>),
        ) -> Result<JournalStart, String> {
            assert_eq!(letter, b'T');
            let mut root = rec(5, true, 5, "", 0);
            root.sequence = 5;
            on_batch(vec![
                root,
                rec(30, true, 5, "docs", 0),
                rec(31, false, 30, "report-2026.pdf", 100),
            ]);
            on_batch(vec![rec(32, false, 30, "notes.txt", 10)]);
            Ok(JournalStart {
                journal_id: 9,
                next_usn: 1000,
            })
        }

        fn follow(
            &self,
            _letter: u8,
            start: JournalStart,
            on_changes: &mut dyn FnMut(i64, Vec<RecordChange>) -> bool,
        ) -> Result<FollowEnd, String> {
            assert_eq!(start.journal_id, 9);
            let rx = lock(&self.changes).take().expect("followed once");
            let mut usn = start.next_usn;
            loop {
                match rx.recv_timeout(Duration::from_millis(50)) {
                    Ok(batch) => {
                        usn += 1;
                        if !on_changes(usn, batch) {
                            return Ok(FollowEnd::Stopped);
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        if !on_changes(usn, Vec::new()) {
                            return Ok(FollowEnd::Stopped);
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(FollowEnd::Closed),
                }
            }
        }
    }

    fn wait_for(core: &Core, what: &str, ok: impl Fn(&IndexStatus) -> bool) -> IndexStatus {
        let start = Instant::now();
        loop {
            let s = core.status();
            if ok(&s) {
                return s;
            }
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "waited for {what}: {s:?}"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn names(core: &Core, text: &str) -> Vec<String> {
        let r = core.search(&request(text, SortKey::Name, false));
        core.rows(r.view_id, 0, 100)
            .rows
            .into_iter()
            .map(|row| row.name)
            .collect()
    }

    #[test]
    fn reads_volumes_through_the_source_and_follows_changes() {
        let (tx, rx) = mpsc::channel();
        let source = Arc::new(FakeSource {
            changes: Mutex::new(Some(rx)),
        });
        let core = Arc::new(Core::new().with_volume_source(source));
        let roots = vec![CrawlRoot::drive('T')];
        core.start_indexing(roots, false, |_| {});
        let s = wait_for(&core, "the scan", |s| {
            s.state == "ready" && s.live_volumes == 1
        });
        assert_eq!((s.source, s.indexed, s.found), ("service", 4, 4));
        assert_eq!(names(&core, "report"), ["report-2026.pdf"]);

        // A new file, a rename and a delete arrive from the journal.
        tx.send(vec![
            RecordChange::Upsert(rec(40, false, 30, "report-2027.pdf", 7)),
            RecordChange::Upsert(rec(31, false, 30, "old-report.pdf", 100)),
            RecordChange::Remove(fref(32, 1)),
        ])
        .unwrap();
        wait_for(&core, "the changes", |s| s.live_changes == 3);
        // Published within a second or so of the last search (searching
        // counts as typing, which holds publishing back).
        let start = Instant::now();
        while names(&core, "report") != ["old-report.pdf", "report-2027.pdf"] {
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "{:?}",
                names(&core, "report")
            );
            std::thread::sleep(QUIET_AFTER_TYPING + PUBLISH_EVERY);
        }
        assert!(names(&core, "notes").is_empty());
        assert_eq!(core.status().indexed, 4);

        // The source going away ends following; the index stays.
        drop(tx);
        wait_for(&core, "the end of following", |s| s.live_volumes == 0);
        assert_eq!(names(&core, "report").len(), 2);
    }

    #[test]
    fn roots_the_source_cannot_serve_are_crawled() {
        let dir = TempDir::new("mixed");
        let source = Arc::new(FakeSource {
            changes: Mutex::new(None),
        });
        let core = Arc::new(Core::new().with_volume_source(source));
        let roots = vec![CrawlRoot {
            path: dir.0.clone(),
            name: "U:".into(),
        }];
        core.start_indexing(roots, false, |_| {});
        let s = wait_for(&core, "the crawl", |s| s.state == "ready");
        assert_eq!((s.source, s.indexed, s.live_volumes), ("crawl", 8, 0));
    }
}
