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
//! - At start, a snapshot saved from such an index carries each volume's
//!   journal id and checkpoint and the store's MFT record numbers (M1.7).
//!   When the source still has those journals and they still hold the
//!   checkpoints, the snapshot is installed, the record maps are rebuilt from
//!   it and the journals are followed from the checkpoints, so nothing is
//!   read again; otherwise the volumes are read as above. The followed index
//!   is saved every few minutes when it changed and when the app exits.

use crate::columns::{self, Cell, RowColumns, RunValues};
use crate::userdata::UserData;
use gf_engine::index::snapshot::{self, VolumeRecord};
use gf_engine::index::store::{ColumnConfig, EntryId, Store, UNKNOWN_U64};
use gf_engine::query::{DateOrder, Query, SearchEpoch, SearchOptions, SearchOutcome, Searcher};
use gf_engine::results::{
    Highlighter, NoExtra, Range16, Row, SortIndex, SortSpec, SortedResults, delta_limit,
};
use gf_engine::source::crawler::{CrawlOptions, CrawlProgress, CrawlRoot, crawl};
use gf_engine::source::ntfs::entries::{
    ApplyStats, NtfsBuilder, RecordChange, RecordState, VolumeMap,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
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

/// How often a followed index is saved at most (when it changed), so the
/// next start replays only the journal since then.
const SAVE_EVERY: Duration = Duration::from_secs(5 * 60);

/// A volume the source can serve, and where its journal stands now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SourceVolume {
    /// Drive letter, `b'C'`.
    pub letter: u8,
    /// The journal's id; 0 when the volume has none.
    pub journal_id: u64,
    /// The oldest USN the journal still holds.
    pub first_usn: i64,
    /// The USN the journal writes next.
    pub next_usn: i64,
}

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
    /// The volumes it can scan and follow; empty when it is not available.
    fn volumes(&self) -> Vec<SourceVolume>;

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
    /// Sort data of the last published copy. The store tracks its changes
    /// since this sort data's base (`Store::track_changes`), so the next copy
    /// gets a delta instead of a build.
    sort: Option<SortIndex>,
    /// Volumes still followed.
    following: usize,
    /// One record per volume; each checkpoint is the USN up to which the
    /// volume's changes are in `store`.
    volumes: Vec<VolumeRecord>,
    /// What the changes did so far.
    stats: ApplyStats,
    /// The extra sources and their roots (M3.7).
    sources: Vec<crate::sources::Source>,
    /// Watchers or schedules read sources again, so the publisher stays.
    watching: bool,
    /// Stops the watchers when the live index goes.
    watchers: Watchers,
    /// Date recently changed (FILETIME) of the entries the updates changed
    /// (IDX-047).
    recent: HashMap<EntryId, u64>,
}

/// Stop flags of the watchers of one live index; dropping it stops them.
#[derive(Default)]
struct Watchers(Vec<Arc<AtomicBool>>);

impl Drop for Watchers {
    fn drop(&mut self) {
        for s in &self.0 {
            s.store(true, Ordering::Relaxed);
        }
    }
}

/// Seconds since 1970.
fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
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
    /// The volumes it holds, with the journal checkpoints its content
    /// includes; empty for crawled indexes (they are saved after each crawl).
    pub volumes: Vec<VolumeRecord>,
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
    /// Marks the query's matches in the rows; `None` for the empty search.
    pub highlighter: Option<Highlighter>,
    /// The extra columns made for this view's rows (M3.4).
    pub columns: Mutex<RowColumns>,
}

/// The `search` command's argument.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SearchRequest {
    /// The search text (Everything syntax).
    pub text: String,
    /// Sort column, by its property name (`name`, `size`, `extension`, ...;
    /// M3.4, `columns::sort_key`); empty for the name.
    pub sort: String,
    /// Descending order.
    pub descending: bool,
    /// Secondary sort column; empty for none (SORT-004).
    pub secondary_sort: String,
    /// Secondary sort descending.
    pub secondary_descending: bool,
    /// Tertiary sort column; empty for none.
    pub tertiary_sort: String,
    /// Tertiary sort descending.
    pub tertiary_descending: bool,
    /// Mix folders and files in the name order (`sort_mix`, SORT-005).
    pub sort_mix: bool,
    /// Search > Match Case.
    pub match_case: bool,
    /// Search > Match Whole Word.
    pub match_whole_word: bool,
    /// Search > Match Path.
    pub match_path: bool,
    /// Search > Match Diacritics.
    pub match_diacritics: bool,
    /// Search > Match Prefix (OPT-005).
    pub match_prefix: bool,
    /// Search > Match Suffix (OPT-006).
    pub match_suffix: bool,
    /// Search > Ignore Punctuation (OPT-007).
    pub ignore_punctuation: bool,
    /// Search > Ignore White-space (OPT-008).
    pub ignore_whitespace: bool,
    /// Search > Enable Regex: the whole text is one regex (OPT-009).
    pub regex: bool,
    /// The active filter's name; empty for none (FLT-006).
    pub filter: String,
}

impl SearchRequest {
    /// The sort spec of the request's sort columns.
    pub fn sort_spec(&self) -> SortSpec {
        columns::sort_spec(
            &[
                (self.sort.as_str(), self.descending),
                (self.secondary_sort.as_str(), self.secondary_descending),
                (self.tertiary_sort.as_str(), self.tertiary_descending),
            ],
            self.sort_mix,
        )
    }

    fn options(&self) -> SearchOptions {
        SearchOptions {
            match_case: self.match_case,
            match_whole_word: self.match_whole_word,
            match_path: self.match_path,
            match_diacritics: self.match_diacritics,
            match_prefix: self.match_prefix,
            match_suffix: self.match_suffix,
            ignore_punctuation: self.ignore_punctuation,
            ignore_whitespace: self.ignore_whitespace,
            regex: self.regex,
            first_day_of_week: date_locale().0,
            date_order: date_locale().1,
            ..SearchOptions::DEFAULT
        }
    }
}

/// The Windows locale's week start and date order, read once (M3.1c);
/// Everything's defaults when it cannot be read.
fn date_locale() -> (u8, DateOrder) {
    static LOCALE: std::sync::OnceLock<(u8, DateOrder)> = std::sync::OnceLock::new();
    *LOCALE.get_or_init(|| match gf_winapp::date_locale() {
        Some((day, order)) => (
            day,
            match order {
                gf_winapp::DateFieldOrder::DayMonthYear => DateOrder::DayMonthYear,
                gf_winapp::DateFieldOrder::MonthDayYear => DateOrder::MonthDayYear,
                gf_winapp::DateFieldOrder::YearMonthDay => DateOrder::YearMonthDay,
            },
        ),
        None => (0, DateOrder::DayMonthYear),
    })
}

/// Counts and total size of selected rows (or of all results).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectionSummary {
    /// Rows.
    pub count: u64,
    /// Files among them.
    pub files: u64,
    /// Folders among them.
    pub folders: u64,
    /// Bytes.
    pub size: u64,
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
    /// Matched text in `name`: `[start, end)` in UTF-16 code units; left out
    /// when empty.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub name_highlights: Vec<Range16>,
    /// Matched text in `path`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub path_highlights: Vec<Range16>,
    /// How often it was opened (run history, HIST-006); left out when never.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run_count: Option<u64>,
    /// When it was last opened, in milliseconds since 1970.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub date_run: Option<i64>,
    /// The values of the extra columns the UI asked for, in its order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<Cell>,
}

impl From<Row> for RowDto {
    fn from(r: Row) -> Self {
        Self {
            name: r.name,
            path: r.path,
            folder: r.folder,
            size: r.size,
            modified: r.date_modified.map(filetime_to_unix_ms),
            name_highlights: r.name_highlights,
            path_highlights: r.path_highlights,
            run_count: None,
            date_run: None,
            values: Vec::new(),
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
    /// The index came from the saved index and the USN journals since it was
    /// saved, without reading the volumes (`elapsed_ms` is then the time
    /// until it was followed live).
    pub replay: bool,
    /// Updates are not published (Index > Pause Updates).
    pub paused: bool,
    /// The file list searched in place of the index, if one is open.
    pub file_list: Option<String>,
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
    /// The last indexing replayed the journals instead (see
    /// [`IndexStatus::replay`]).
    replay: bool,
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
    /// A file list opened in place of the index (EFU-008, M3.7c).
    opened: RwLock<Option<(PathBuf, Arc<Index>)>>,
    /// The File List Editor's list (EFU-010).
    editor: Mutex<crate::filelist::Editor>,
    /// Date recently changed by entry of the published index (IDX-047).
    recent: RwLock<Arc<HashMap<EntryId, u64>>>,
    /// The index journal (IDX-048).
    journal: Mutex<crate::journal::Journal>,
    /// Updates are applied but not published (IDX-049); `update_once`
    /// publishes once.
    paused: AtomicBool,
    update_once: AtomicBool,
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
    /// Generation of the store saved last, so an unchanged index is not
    /// saved again.
    saved_generation: AtomicU64,
    /// Filters, macros, bookmarks, histories and settings (M3.3).
    user: Mutex<UserData>,
    /// File actions that can be undone (M3.5).
    undo: Mutex<crate::fileops::UndoHistory>,
    /// What is indexed besides the volumes, and what is left out (M3.7).
    extras: Mutex<IndexExtras>,
}

/// A folder index (IDX-030): a root named by its full path.
#[derive(Clone, Debug)]
pub struct FolderRoot {
    /// Where to list and the root's name (`D:\Projects`).
    pub root: CrawlRoot,
    /// Index the folders below too (`folder_subfolders`).
    pub subfolders: bool,
    /// Follow its changes (`folder_monitor_changes`, M3.7b).
    pub monitor: bool,
    /// When it is read again besides that (M3.7b).
    pub schedule: crate::sources::Schedule,
}

/// What the app indexes besides the volumes it passes to
/// [`Core::start_indexing`], and what every index leaves out (M3.7).
#[derive(Clone, Debug, Default)]
pub struct IndexExtras {
    /// Folder indexes.
    pub folders: Vec<FolderRoot>,
    /// File lists (`.efu`) whose entries join the index.
    pub file_lists: Vec<PathBuf>,
    /// Follow changes to the file lists (`filelist_monitor_changes`).
    pub monitor_file_lists: bool,
    /// Crawled volumes whose changes are followed (by root name).
    pub monitored_volumes: Vec<String>,
    /// Exclusions.
    pub exclusions: gf_engine::index::exclude::Exclusions,
    /// The optional columns (`index_size`, `index_date_*`,
    /// `index_attributes`).
    pub columns: ColumnConfig,
}

impl IndexExtras {
    /// The columns to build with: attributes too when hidden or system items
    /// are left out.
    pub fn build_columns(&self) -> ColumnConfig {
        let mut c = self.columns;
        c.attributes |= self.exclusions.needs_attributes();
        c
    }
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

    /// Uses `user` for filters, macros, histories and settings.
    #[must_use]
    pub fn with_user_data(self, user: UserData) -> Self {
        *lock(&self.user) = user;
        self.apply_index_settings();
        self
    }

    /// Applies `journal_max_size` and `monitor_pause` from the settings
    /// (M3.7d).
    pub fn apply_index_settings(&self) {
        let (kb, paused) = {
            let u = lock(&self.user);
            (
                u.settings
                    .get("journal_max_size")
                    .trim()
                    .parse()
                    .unwrap_or(1024),
                u.settings.flag("monitor_pause"),
            )
        };
        lock(&self.journal).set_max_kb(kb);
        self.set_paused(paused);
    }

    /// The undo history of file actions (locked).
    pub fn undo(&self) -> std::sync::MutexGuard<'_, crate::fileops::UndoHistory> {
        lock(&self.undo)
    }

    /// The user's lists and settings (locked).
    pub fn user(&self) -> std::sync::MutexGuard<'_, UserData> {
        lock(&self.user)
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

    /// What searches run on: the opened file list, else the index.
    pub fn searched(&self) -> Option<Arc<Index>> {
        let opened = self.opened.read().unwrap_or_else(PoisonError::into_inner);
        match opened.as_ref() {
            Some((_, i)) => Some(i.clone()),
            None => self.index(),
        }
    }

    /// Opens a file list in place of the index (EFU-008): searches run on it
    /// until [`Core::close_file_list`]. Returns its entry count.
    ///
    /// # Errors
    ///
    /// The list cannot be read.
    pub fn open_file_list(&self, path: &std::path::Path) -> Result<u64, String> {
        let store = crate::filelist::read_store(path)?;
        let n = store.len() as u64;
        let sort = SortIndex::build(&store);
        let index = Index {
            store,
            sort,
            partial: false,
            saved_ms: None,
            volumes: Vec::new(),
        };
        *self.opened.write().unwrap_or_else(PoisonError::into_inner) =
            Some((path.to_path_buf(), Arc::new(index)));
        lock(&self.session).searcher.clear();
        Ok(n)
    }

    /// Searches the index again. False when no list was open.
    pub fn close_file_list(&self) -> bool {
        let was = self
            .opened
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
            .is_some();
        if was {
            lock(&self.session).searcher.clear();
        }
        was
    }

    /// The file list open in place of the index.
    pub fn opened_list(&self) -> Option<PathBuf> {
        self.opened
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .map(|(p, _)| p.clone())
    }

    /// The date recently changed values for a view of `index`: none for an
    /// opened file list.
    fn recent_for(&self, index: &Arc<Index>) -> Arc<HashMap<EntryId, u64>> {
        let opened = self.opened.read().unwrap_or_else(PoisonError::into_inner);
        if opened.as_ref().is_some_and(|(_, i)| Arc::ptr_eq(i, index)) {
            return Arc::default();
        }
        drop(opened);
        self.recent
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The index journal (IDX-048).
    pub fn journal(&self) -> std::sync::MutexGuard<'_, crate::journal::Journal> {
        lock(&self.journal)
    }

    /// Index > Pause Updates (IDX-049): changes are still applied, but the
    /// results do not change until resumed or [`Core::update_now`].
    pub fn set_paused(&self, on: bool) {
        self.paused.store(on, Ordering::Relaxed);
    }

    /// Index > Update Indexes: publishes the changes once while paused.
    pub fn update_now(&self) {
        self.update_once.store(true, Ordering::Relaxed);
    }

    /// The File List Editor's list.
    pub fn editor(&self) -> std::sync::MutexGuard<'_, crate::filelist::Editor> {
        lock(&self.editor)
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
        let Some(index) = self.searched() else {
            return reply;
        };
        let spec = request.sort_spec();
        let start = Instant::now();
        let mut highlighter = None;
        // The syntax options of the Search page (OPTS-004).
        let options = crate::options::syntax(request.options(), &lock(&self.user).settings);
        // Macros of the user's lists (FLT-002, BM-003), the active filter
        // (FLT-006) and the highlighting settings (HL-001, HL-002).
        let (text, filter, highlight, filename_only) = {
            let user = lock(&self.user);
            let typed = crate::options::typed_text(&request.text, &options, &user.settings);
            let text = user.macro_table().expand(&typed).into_owned();
            let filter = user
                .filters
                .find(&request.filter)
                .filter(|f| !f.is_everything())
                .map(|f| {
                    let filter_text = user.macro_table().expand(&f.search).into_owned();
                    Query::parse(&filter_text, &f.flags.apply(&options))
                });
            (
                text,
                filter,
                user.settings.flag("highlight_search_terms"),
                user.settings.flag("highlight_filename_only"),
            )
        };
        // Values the app keeps, when a sort key reads them (run count, date
        // run, date recently changed).
        let runs = columns::uses_runs(&spec).then(|| {
            let recent = self.recent_for(&index);
            RunValues(lock(&self.user).run_entries(&index.store), recent)
        });
        let sort = |results: Option<&gf_engine::query::ResultSet>| {
            let extra: &dyn gf_engine::results::ExtraValues = match &runs {
                Some(r) => r,
                None => &NoExtra,
            };
            SortedResults::with_spec(&index.store, &index.sort, results, &spec, extra, &token)
        };
        let results = if text.trim().is_empty() && filter.is_none() {
            session.searcher.clear();
            reply.search_ms = 0.0;
            let Ok(sorted) = sort(None) else {
                reply.cancelled = true;
                return reply;
            };
            reply.sort_ms = ms(start.elapsed());
            sorted
        } else {
            let mut query = Query::parse(&text, &options);
            if let Some(f) = &filter {
                query = query.filtered(f);
            }
            highlighter = Some(Highlighter::new(&query).filename_only(filename_only))
                .filter(|h| highlight && !h.is_empty() && !text.trim().is_empty());
            match session.searcher.search(&index.store, query, &token) {
                SearchOutcome::Cancelled => {
                    reply.cancelled = true;
                    return reply;
                }
                SearchOutcome::Complete { results, refined } => {
                    reply.refined = refined;
                    reply.search_ms = ms(start.elapsed());
                    let t = Instant::now();
                    let Ok(sorted) = sort(Some(&results)) else {
                        reply.cancelled = true;
                        return reply;
                    };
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
        *self.view.write().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(View {
            id,
            index,
            results,
            highlighter,
            columns: Mutex::default(),
        }));
        reply
    }

    /// Runs the last search again (after the index changed).
    pub fn rerun(&self) -> Option<SearchReply> {
        let last = lock(&self.session).last.clone()?;
        Some(self.run_search(&last))
    }

    /// Up to `count` rows of view `view_id` from row `start`.
    pub fn rows(&self, view_id: u64, start: u64, count: u64) -> RowsReply {
        self.rows_with(view_id, start, count, &[])
    }

    /// Up to `count` rows of view `view_id` from row `start`, with the values
    /// of the extra `columns` (property names, M3.4) in `values`.
    pub fn rows_with(&self, view_id: u64, start: u64, count: u64, columns: &[String]) -> RowsReply {
        let count = count.min(1000) as usize;
        match self.view() {
            Some(v) if v.id == view_id => {
                let store = &v.index.store;
                let rows = v.results.rows_highlighted(
                    store,
                    start as usize,
                    count,
                    v.highlighter.as_ref(),
                );
                let runs = {
                    let recent = self.recent_for(&v.index);
                    let mut user = lock(&self.user);
                    (!user.run_history.is_empty() || !recent.is_empty())
                        .then(|| RunValues(user.run_entries(store), recent))
                };
                let props = columns::property_ids(columns);
                let mut made = lock(&v.columns);
                let rows = rows
                    .into_iter()
                    .map(|r| {
                        let id = EntryId::new(r.id);
                        let run = runs.as_ref().and_then(|m| m.0.get(&id));
                        let mut dto = RowDto::from(r);
                        if let Some(run) = run {
                            dto.run_count = Some(run.count);
                            dto.date_run = (run.last != 0).then(|| filetime_to_unix_ms(run.last));
                        }
                        if !props.is_empty() {
                            dto.values = made.cells(store, id, &props, runs.as_ref());
                        }
                        dto
                    })
                    .collect();
                RowsReply {
                    view_id,
                    start,
                    rows,
                    stale: false,
                }
            }
            _ => RowsReply {
                view_id,
                start,
                rows: Vec::new(),
                stale: true,
            },
        }
    }

    /// The first row from `from` on (wrapping around) whose name starts with
    /// `prefix`, ignoring case (type-ahead, SEL-003, KEY-020). `None` when no
    /// row does or the view is stale.
    pub fn find_row(&self, view_id: u64, prefix: &str, from: u64) -> Option<u64> {
        let v = self.view().filter(|v| v.id == view_id)?;
        let n = v.results.len();
        if n == 0 || prefix.is_empty() {
            return None;
        }
        let want: Vec<char> = prefix.chars().flat_map(char::to_lowercase).collect();
        let store = &v.index.store;
        let from = (from as usize).min(n - 1);
        (from..n)
            .chain(0..from)
            .find(|&row| {
                v.results.id_at(row).is_some_and(|id| {
                    let name = store.name(id).to_string();
                    let mut have = name.chars().flat_map(char::to_lowercase);
                    want.iter().all(|c| have.next() == Some(*c))
                })
            })
            .map(|r| r as u64)
    }

    /// Full paths of rows `ranges` (inclusive) of view `view_id`, at most
    /// `max`, with whether each is a folder. `None` for a stale view.
    pub fn paths(
        &self,
        view_id: u64,
        ranges: &[(u64, u64)],
        max: usize,
    ) -> Option<Vec<(String, bool)>> {
        let v = self.view().filter(|v| v.id == view_id)?;
        let store = &v.index.store;
        let mut out = Vec::new();
        for &(a, b) in ranges {
            for row in a..=b {
                if out.len() >= max {
                    return Some(out);
                }
                let Some(id) = v.results.id_at(row as usize) else {
                    break;
                };
                let mut path = store.full_path(id);
                if store.is_root(id) && path.ends_with(':') {
                    path.push('\\');
                }
                out.push((path, store.is_folder(id)));
            }
        }
        Some(out)
    }

    /// Writes rows `ranges` of view `view_id` (every row when empty) in
    /// `format` with `columns` (ACT-018). `None` for a stale view.
    pub fn export(
        &self,
        view_id: u64,
        ranges: &[(u64, u64)],
        columns: &[String],
        format: gf_engine::efu::ExportFormat,
        out: impl std::io::Write,
    ) -> Option<std::io::Result<()>> {
        let v = self.view().filter(|v| v.id == view_id)?;
        let store = &v.index.store;
        let n = v.results.len() as u64;
        let all = [(0, n.saturating_sub(1))];
        let ranges = if ranges.is_empty() && n > 0 {
            &all[..]
        } else {
            ranges
        };
        let rows = ranges
            .iter()
            .flat_map(|&(a, b)| a..=b.min(n.saturating_sub(1)))
            .filter_map(|row| v.results.id_at(row as usize));
        let runs = {
            let recent = self.recent_for(&v.index);
            let mut user = lock(&self.user);
            (!user.run_history.is_empty() || !recent.is_empty())
                .then(|| RunValues(user.run_entries(store), recent))
        };
        let props = columns::property_ids(columns);
        let heads: Vec<gf_engine::efu::ExportColumn> = props
            .iter()
            .map(|&p| gf_engine::efu::ExportColumn {
                title: columns::title_of(gf_engine::props::info(p).name),
                kind: gf_engine::props::info(p).kind,
            })
            .collect();
        let mut made = lock(&v.columns);
        Some(gf_engine::efu::export(
            store,
            rows,
            format,
            &heads,
            |id| made.values(store, id, &props, runs.as_ref()),
            out,
        ))
    }

    /// Counts and sizes of rows `ranges` (inclusive) of view `view_id`, or of
    /// every row when `ranges` is empty (SB-001). Folder sizes count only
    /// with `include_folders` (`include_selected_folder_size_in_statusbar`).
    /// `None` for a stale view.
    pub fn selection_summary(
        &self,
        view_id: u64,
        ranges: &[(u64, u64)],
        include_folders: bool,
    ) -> Option<SelectionSummary> {
        let v = self.view().filter(|v| v.id == view_id)?;
        let store = &v.index.store;
        let n = v.results.len() as u64;
        let all = [(0, n.saturating_sub(1))];
        let ranges = if ranges.is_empty() && n > 0 {
            &all[..]
        } else {
            ranges
        };
        let mut s = SelectionSummary::default();
        for &(a, b) in ranges {
            for row in a..=b.min(n.saturating_sub(1)) {
                let Some(id) = v.results.id_at(row as usize) else {
                    break;
                };
                s.count += 1;
                let folder = store.is_folder(id);
                if folder {
                    s.folders += 1;
                } else {
                    s.files += 1;
                }
                if !folder || include_folders {
                    s.size += store.size(id).filter(|&x| x != UNKNOWN_U64).unwrap_or(0);
                }
            }
        }
        Some(s)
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

    /// Records that row `row` of view `view_id` was opened (run history,
    /// HIST-006). Returns its full path.
    pub fn record_run(&self, view_id: u64, row: u64) -> Option<String> {
        let path = self.full_path(view_id, row)?;
        lock(&self.user).record_run(&path, now_filetime());
        Some(path)
    }

    /// Sets the run count of row `row` of view `view_id` (HIST-007).
    pub fn set_run_count(&self, view_id: u64, row: u64, count: u64) -> Option<String> {
        let path = self.full_path(view_id, row)?;
        lock(&self.user).set_run_count(&path, count, now_filetime());
        Some(path)
    }

    /// The row of view `view_id` with the highest run count (HIST-008:
    /// Enter in the search box selects it); on a tie the most recently run,
    /// then the first row. `None` when no result was ever run.
    pub fn top_run_row(&self, view_id: u64) -> Option<u64> {
        let v = self.view().filter(|v| v.id == view_id)?;
        let mut user = lock(&self.user);
        if user.run_history.is_empty() {
            return None;
        }
        let runs = user.run_entries(&v.index.store);
        if runs.is_empty() {
            return None;
        }
        v.results
            .rows_where(|id| runs.contains_key(&id))
            .into_iter()
            .max_by(|(ra, a), (rb, b)| {
                let (a, b) = (&runs[a], &runs[b]);
                a.count
                    .cmp(&b.count)
                    .then(a.last.cmp(&b.last))
                    .then(rb.cmp(ra))
            })
            .map(|(row, _)| row as u64)
    }

    /// Records a search in the search history (HIST-001: Enter in the search
    /// box, or an action on a result).
    pub fn record_search(&self, text: &str) {
        lock(&self.user).record_search(text, now_filetime());
    }

    /// Makes `store` the searchable index.
    pub fn install(&self, store: Store, partial: bool) {
        let sort = SortIndex::build(&store);
        self.install_index(Index {
            store,
            sort,
            partial,
            saved_ms: None,
            volumes: Vec::new(),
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
                    volumes: snap.volumes,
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
        self.save_volumes(&Self::records(roots))
    }

    /// Volume records for crawled roots (no journal to follow).
    fn records(roots: &[CrawlRoot]) -> Vec<VolumeRecord> {
        let now = gf_engine::source::crawler::filetime(SystemTime::now());
        roots
            .iter()
            .map(|r| VolumeRecord {
                name: r.name.clone(),
                path: r.path.to_string_lossy().into_owned(),
                last_scan: now,
                ..VolumeRecord::default()
            })
            .collect()
    }

    /// [`Core::save`] with the volume records given.
    fn save_volumes(&self, volumes: &[VolumeRecord]) -> Option<u64> {
        let index = self.index()?;
        self.save_index(&index, volumes, false)
    }

    /// Saves the current index if it was read through the volume source (or
    /// replayed) and changed since it was last saved, with the journal
    /// checkpoints its content includes. Called every few minutes while
    /// changes are followed and when the app exits. Returns the file size.
    pub fn save_current(&self) -> Option<u64> {
        let index = self.index()?;
        if index.volumes.is_empty() {
            return None;
        }
        self.save_index(&index, &index.volumes, true)
    }

    fn save_index(
        &self,
        index: &Index,
        volumes: &[VolumeRecord],
        only_if_changed: bool,
    ) -> Option<u64> {
        let path = self.snapshot.as_ref()?;
        if index.partial || index.saved_ms.is_some() {
            return None;
        }
        let _one_at_a_time = lock(&self.saving);
        if only_if_changed
            && self.saved_generation.load(Ordering::Relaxed) == index.store.generation()
        {
            return None;
        }
        match snapshot::save(path, &index.store, Some(&index.sort), volumes) {
            Ok(bytes) => {
                self.saved_generation
                    .store(index.store.generation(), Ordering::Relaxed);
                Some(bytes)
            }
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
            replay: c.replay,
            paused: self.paused.load(Ordering::Relaxed),
            file_list: self.opened_list().map(|p| p.to_string_lossy().into_owned()),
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
            c.replay = false;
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
                if core.index_from_source(id, &roots, &notify, restored) {
                    return;
                }
                let partials = first && !restored;
                // The volumes and the folder indexes in one crawl (M3.7).
                let extras = core.extras();
                let mut all = roots.clone();
                all.extend(extras.folders.iter().map(|f| f.root.clone()));
                let options = CrawlOptions {
                    columns: extras.build_columns(),
                    partial_every: partials.then_some(Duration::from_millis(750)),
                    ..CrawlOptions::default()
                };
                let done = crawl(&all, &options, &progress, &cancel, |store| {
                    if core.is_current(id) {
                        core.install(store, true);
                        core.announce(&*notify);
                    }
                });
                if let Ok(mut done) = done
                    && core.is_current(id)
                {
                    // The folder indexes are in the crawl; the file lists are
                    // read and grafted (M3.7).
                    let mut sources = crate::sources::sources_for(&extras, &[], unix_now());
                    crate::sources::prepare(&mut done.store, &sources, &extras);
                    crate::sources::claim(&done.store, &mut sources);
                    crate::sources::read_lists(&mut done.store, &mut sources, &extras);
                    core.install(done.store, false);
                    // Watched or scheduled sources keep a live index (M3.7b),
                    // armed before the run reports ready.
                    if sources.iter().any(crate::sources::Source::live) {
                        core.watch_crawled(id, &roots, sources, &notify);
                    }
                    // Saved before the run reports ready, so a ready index is
                    // on disk too.
                    core.save(&roots);
                    core.finish_run(done.elapsed, false);
                    core.announce(&*notify);
                }
            })
            .expect("start the indexing thread");
    }

    /// Sets what is indexed besides the volumes and what is left out; the
    /// next indexing run uses it (M3.7).
    pub fn set_extras(&self, extras: IndexExtras) {
        *lock(&self.extras) = extras;
    }

    /// The extras now.
    pub fn extras(&self) -> IndexExtras {
        lock(&self.extras).clone()
    }

    /// Asks for the sources named `name` (a root name or a file list's path;
    /// all with `None`) to be read again now (IDX-023). Returns how many
    /// sources of the live index will be; 0 when there is no live index with
    /// sources (the app then indexes again).
    pub fn rescan(&self, name: Option<&str>) -> usize {
        let mut live = lock(&self.live);
        let Some(l) = live.as_mut() else {
            return 0;
        };
        let mut n = 0;
        for s in &mut l.sources {
            let hit = name.is_none_or(|want| match &s.key {
                crate::sources::SourceKey::Root(r) => {
                    r.eq_ignore_ascii_case(want.trim_end_matches('\\'))
                }
                crate::sources::SourceKey::List(p) => {
                    p.to_string_lossy().eq_ignore_ascii_case(want)
                }
            });
            if hit {
                s.forced = true;
                n += 1;
            }
        }
        n
    }

    /// A journal change as the exclusions allow it: an item they leave out
    /// becomes a removal (so it leaves the index if it was there).
    fn filter_change(
        ex: &gf_engine::index::exclude::Exclusions,
        store: &Store,
        map: &VolumeMap,
        change: &RecordChange,
    ) -> Option<RecordChange> {
        let RecordChange::Upsert(s) = change else {
            return None;
        };
        let first = s.names.first()?;
        let name = first.name.as_name().to_string_lossy().into_owned();
        let parent = map
            .entry(store, first.parent.record)
            .map(|p| store.full_path(p));
        let path = parent.map_or_else(|| name.clone(), |p| format!("{p}\\{name}"));
        ex.excludes(&path, &name, s.folder, s.meta.attributes)
            .then_some(RecordChange::Remove(
                gf_engine::source::ntfs::FileReference {
                    record: s.record,
                    sequence: s.sequence,
                },
            ))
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
    /// caller crawls. With `restored` (the snapshot is installed), the
    /// journals are replayed from its checkpoints when they still can be.
    fn index_from_source(
        self: &Arc<Self>,
        id: u64,
        roots: &[CrawlRoot],
        notify: &Notify,
        restored: bool,
    ) -> bool {
        let Some(source) = self.source.clone() else {
            return false;
        };
        let available = source.volumes();
        // The volumes the source serves; the rest are crawled with the folder
        // indexes and grafted next to them (M3.7).
        let served_letter =
            |r: &CrawlRoot| drive_letter(r).filter(|l| available.iter().any(|v| v.letter == *l));
        let (served, rest): (Vec<CrawlRoot>, Vec<CrawlRoot>) = roots
            .iter()
            .cloned()
            .partition(|r| served_letter(r).is_some());
        let letters: Vec<u8> = served.iter().filter_map(served_letter).collect();
        if letters.is_empty() {
            return false;
        }
        let all = roots;
        let roots = served.as_slice();
        if restored {
            match self.replay(id, all, roots, &rest, &letters, &available, &source, notify) {
                Ok(()) => return true,
                Err(why) => eprintln!("Glass Finder: reading the volumes again: {why}"),
            }
        }
        let start = Instant::now();
        let scanned = lock(&self.crawling).scanned.clone();
        let extras = self.extras();
        let mut builder = NtfsBuilder::new(extras.build_columns(), 1 << 20);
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
        let (mut store, mut maps) = (built.store, built.maps);
        if let Some((_, ids)) = gf_engine::index::exclude::apply(&mut store, &extras.exclusions) {
            for m in &mut maps {
                m.remap(&ids);
            }
        }
        let cancel = lock(&self.crawling).cancel.clone();
        let mut sources = crate::sources::sources_for(&extras, &rest, unix_now());
        crate::sources::read_all(&mut store, &mut sources, &extras, &cancel);
        if !self.is_current(id) {
            return true;
        }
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
        let sort = SortIndex::build(&store);
        self.install_index(Index {
            store: store.clone(),
            sort: sort.clone(),
            partial: false,
            saved_ms: None,
            volumes: volumes.clone(),
        });
        self.finish_run(start.elapsed(), true);
        self.go_live(
            id, all, &letters, &starts, store, maps, sort, volumes, sources, &source, notify,
        );
        self.save_current();
        true
    }

    /// Installs nothing new: the snapshot installed at start becomes the
    /// live index, its record maps rebuilt from the store, and every volume
    /// is followed from the checkpoint it was saved with. Fails, saying why,
    /// when that cannot give the volumes' current content: the drives
    /// changed, a journal was recreated or no longer holds the checkpoint, or
    /// the snapshot has no MFT record numbers (written before M1.7).
    #[allow(clippy::too_many_arguments, reason = "the whole replay setup")]
    fn replay(
        self: &Arc<Self>,
        id: u64,
        all: &[CrawlRoot],
        roots: &[CrawlRoot],
        rest: &[CrawlRoot],
        letters: &[u8],
        available: &[SourceVolume],
        source: &Arc<dyn VolumeSource>,
        notify: &Notify,
    ) -> Result<(), String> {
        let index = self
            .index()
            .filter(|i| i.saved_ms.is_some())
            .ok_or("the saved index was replaced")?;
        let saved = &index.volumes;
        if saved.len() != roots.len() || saved.iter().zip(roots).any(|(v, r)| v.name != r.name) {
            return Err("the saved index holds other drives".into());
        }
        let mut starts = Vec::with_capacity(saved.len());
        for (v, &letter) in saved.iter().zip(letters) {
            let now = available
                .iter()
                .find(|a| a.letter == letter)
                .ok_or("a drive is not served")?;
            if v.usn_journal_id == 0 {
                return Err(format!("{} was saved without a journal position", v.name));
            }
            if now.journal_id != v.usn_journal_id {
                return Err(format!("the USN journal of {} is a new one", v.name));
            }
            if !(now.first_usn..=now.next_usn).contains(&v.checkpoint_usn) {
                return Err(format!(
                    "the USN journal of {} no longer holds the saved position",
                    v.name
                ));
            }
            starts.push(JournalStart {
                journal_id: v.usn_journal_id,
                next_usn: v.checkpoint_usn,
            });
        }
        let store = &index.store;
        let root_ids: Option<Vec<EntryId>> = saved
            .iter()
            .map(|v| {
                store
                    .roots()
                    .find(|&r| store.name(r).to_string_lossy() == v.name)
            })
            .collect();
        let root_ids = root_ids.ok_or("a drive is missing from the saved index")?;
        let maps = VolumeMap::from_store(store, &root_ids)
            .ok_or("the saved index has no MFT record numbers")?;
        if !self.is_current(id) {
            return Ok(());
        }
        let elapsed = lock(&self.crawling)
            .started
            .map_or(Duration::ZERO, |s| s.elapsed());
        // The roots besides the volumes (folder indexes, crawled volumes,
        // file lists) are read again and replace the saved ones (M3.7).
        let mut store = store.clone();
        let mut sort = index.sort.clone();
        // Every root but the served volumes' is an extra one (by id: a file
        // list may hold a root named like a volume).
        let stale: Vec<EntryId> = store.roots().filter(|r| !root_ids.contains(r)).collect();
        for &r in &stale {
            let _ = store.delete_subtree(r);
        }
        let cancel = lock(&self.crawling).cancel.clone();
        let extras = self.extras();
        let mut sources = crate::sources::sources_for(&extras, rest, unix_now());
        crate::sources::read_all(&mut store, &mut sources, &extras, &cancel);
        if !self.is_current(id) {
            return Ok(());
        }
        if !stale.is_empty() || sources.iter().any(|s| !s.roots.is_empty()) {
            sort = SortIndex::build(&store);
            self.install_index(Index {
                store: store.clone(),
                sort: sort.clone(),
                partial: false,
                saved_ms: index.saved_ms,
                volumes: saved.clone(),
            });
        }
        lock(&self.crawling).replay = true;
        self.finish_run(elapsed, true);
        self.go_live(
            id,
            all,
            letters,
            &starts,
            store,
            maps,
            sort,
            saved.clone(),
            sources,
            source,
            notify,
        );
        Ok(())
    }

    /// Makes `store` the writable index and follows every volume with a
    /// journal from `starts`, publishing the changes.
    #[allow(clippy::too_many_arguments, reason = "the whole live setup")]
    fn go_live(
        self: &Arc<Self>,
        id: u64,
        roots: &[CrawlRoot],
        letters: &[u8],
        starts: &[JournalStart],
        store: Store,
        maps: Vec<VolumeMap>,
        sort: SortIndex,
        volumes: Vec<VolumeRecord>,
        sources: Vec<crate::sources::Source>,
        source: &Arc<dyn VolumeSource>,
        notify: &Notify,
    ) {
        let mut store = store;
        let watching = sources.iter().any(crate::sources::Source::live);
        // Changes are tracked from the content `sort` describes.
        store.track_changes();
        let followed: Vec<(usize, u8, JournalStart)> = letters
            .iter()
            .zip(starts)
            .enumerate()
            .filter(|(_, (_, s))| s.journal_id != 0)
            .map(|(v, (&l, &s))| (v, l, s))
            .collect();
        *lock(&self.live) = Some(Live {
            id,
            store,
            maps,
            dirty: false,
            sort: Some(sort),
            following: followed.len(),
            volumes,
            stats: ApplyStats::default(),
            sources,
            watching,
            watchers: Watchers::default(),
            recent: HashMap::new(),
        });
        self.announce(&**notify);
        if watching {
            self.spawn_watchers(id);
            self.spawn_rescanner(id);
        }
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
    }

    /// A crawled index with watched or scheduled sources becomes a live
    /// index of its own (no volumes followed), so their changes are
    /// published as for followed volumes (M3.7b).
    fn watch_crawled(
        self: &Arc<Self>,
        id: u64,
        roots: &[CrawlRoot],
        sources: Vec<crate::sources::Source>,
        notify: &Notify,
    ) {
        let Some(index) = self.index() else {
            return;
        };
        let mut store = index.store.clone();
        store.track_changes();
        *lock(&self.live) = Some(Live {
            id,
            store,
            maps: Vec::new(),
            dirty: false,
            sort: Some(index.sort.clone()),
            following: 0,
            volumes: Self::records(roots),
            stats: ApplyStats::default(),
            sources,
            watching: true,
            watchers: Watchers::default(),
            recent: HashMap::new(),
        });
        self.spawn_watchers(id);
        self.spawn_rescanner(id);
        self.spawn_publisher(id, notify.clone());
    }

    /// One watcher per monitored source: a change marks it for reading.
    fn spawn_watchers(self: &Arc<Self>, id: u64) {
        let targets: Vec<(usize, PathBuf, bool)> =
            match lock(&self.live).as_ref().filter(|l| l.id == id) {
                Some(l) => l
                    .sources
                    .iter()
                    .enumerate()
                    .filter_map(|(i, s)| s.watch_target().map(|(p, sub)| (i, p, sub)))
                    .collect(),
                None => return,
            };
        for (i, path, subtree) in targets {
            let stop = Arc::new(AtomicBool::new(false));
            let core = self.clone();
            let started =
                gf_winapp::watch::watch(&path, subtree, 64 * 1024, stop.clone(), move |changes| {
                    let mut live = lock(&core.live);
                    let Some(s) = live
                        .as_mut()
                        .filter(|l| l.id == id)
                        .and_then(|l| l.sources.get_mut(i))
                    else {
                        return;
                    };
                    let hit = changes.iter().any(|c| match c {
                        gf_winapp::watch::Change::Overflow => true,
                        gf_winapp::watch::Change::Path(p) => s.concerns(p),
                    });
                    if hit {
                        s.pending = Some(Instant::now());
                    }
                });
            match started {
                Ok(_) => {
                    if let Some(l) = lock(&self.live).as_mut().filter(|l| l.id == id) {
                        l.watchers.0.push(stop);
                    } else {
                        stop.store(true, Ordering::Relaxed);
                    }
                }
                Err(e) => eprintln!("Glass Finder: {e}"),
            }
        }
    }

    /// Reads sources again when a change waited long enough, a schedule is
    /// due or Rescan Now asked, until the run ends.
    fn spawn_rescanner(self: &Arc<Self>, id: u64) {
        let core = self.clone();
        let cancel = lock(&self.crawling).cancel.clone();
        let spawned = std::thread::Builder::new()
            .name("gf-rescan".into())
            .spawn(move || {
                let offset = gf_winapp::utc_offset_seconds();
                loop {
                    std::thread::sleep(Duration::from_millis(250));
                    if !core.is_current(id) {
                        return;
                    }
                    let now = Instant::now();
                    let wall = unix_now();
                    let due: Vec<(usize, crate::sources::Source)> = {
                        let mut live = lock(&core.live);
                        let Some(l) = live.as_mut().filter(|l| l.id == id) else {
                            return;
                        };
                        l.sources
                            .iter_mut()
                            .enumerate()
                            .filter(|(_, s)| {
                                let since =
                                    s.last_end.map_or(Duration::MAX, |e| now.duration_since(e));
                                s.forced
                                    || s.change_due(now, since)
                                    || s.schedule.due(s.last_scan, wall, offset)
                            })
                            .map(|(i, s)| {
                                s.forced = false;
                                s.pending = None;
                                (i, s.clone())
                            })
                            .collect()
                    };
                    let extras = core.extras();
                    for (i, s) in due {
                        let start = Instant::now();
                        let part = crate::sources::read_one(&s, &extras, &cancel);
                        let mut live = lock(&core.live);
                        let Some(l) = live.as_mut().filter(|l| l.id == id) else {
                            return;
                        };
                        let Some(src) = l.sources.get_mut(i) else {
                            continue;
                        };
                        if let Some(p) = part {
                            crate::sources::replace(&mut l.store, src, &p);
                            l.dirty = true;
                        }
                        src.last_scan = unix_now();
                        src.took = start.elapsed();
                        src.last_end = Some(Instant::now());
                    }
                }
            });
        if let Err(e) = spawned {
            eprintln!("Glass Finder: no thread to read sources again: {e}");
        }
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
                // Items the exclusions leave out stay out (M3.7).
                let ex = core.extras().exclusions;
                let end = source.follow(letter, start, &mut |usn, changes| {
                    // Recent changes and the journal (IDX-047, IDX-048), as set now.
                    let (keep_recent, keep_journal) = {
                        let u = lock(&core.user);
                        (u.settings.flag("index_recent_changes"), u.settings.flag("journal"))
                    };
                    let mut live = lock(&core.live);
                    let Some(l) = live.as_mut().filter(|l| l.id == id) else {
                        return false;
                    };
                    let mut stats = ApplyStats::default();
                    for c in &changes {
                        let filtered = if ex.is_empty() {
                            None
                        } else {
                            Self::filter_change(&ex, &l.store, &l.maps[volume], c)
                        };
                        let applied = filtered.as_ref().unwrap_or(c);
                        if !(keep_recent || keep_journal) {
                            l.maps[volume].apply(&mut l.store, applied, &mut stats);
                            continue;
                        }
                        let gone = match applied {
                            RecordChange::Remove(r) if keep_journal => l.maps[volume]
                                .entry(&l.store, r.record)
                                .map(|e| (l.store.full_path(e), l.store.is_folder(e))),
                            _ => None,
                        };
                        let before = stats;
                        l.maps[volume].apply(&mut l.store, applied, &mut stats);
                        let Some(kind) = crate::journal::Kind::of_stats(&before, &stats) else {
                            continue;
                        };
                        let now = gf_engine::source::crawler::filetime(SystemTime::now());
                        let entry = match applied {
                            RecordChange::Upsert(s) => l.maps[volume].entry(&l.store, s.record),
                            RecordChange::Remove(_) => None,
                        };
                        if keep_recent && let Some(e) = entry {
                            l.recent.insert(e, now);
                        }
                        if keep_journal
                            && let Some((path, folder)) = entry
                                .map(|e| (l.store.full_path(e), l.store.is_folder(e)))
                                .or(gone)
                        {
                            lock(&core.journal).push(kind, folder, path, now);
                        }
                    }
                    l.dirty |= stats.changed();
                    add_stats(&mut l.stats, &stats);
                    if let Some(v) = l.volumes.get_mut(volume) {
                        v.checkpoint_usn = usn;
                    }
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
    /// changes, until another indexing run starts or nothing is followed, and
    /// saves the published index every [`SAVE_EVERY`] when it changed.
    fn spawn_publisher(self: &Arc<Self>, id: u64, notify: Notify) {
        let core = self.clone();
        let spawned = std::thread::Builder::new()
            .name("gf-publish".into())
            .spawn(move || {
                let mut wait = PUBLISH_EVERY;
                let mut last_save = Instant::now();
                loop {
                    std::thread::sleep(wait);
                    let typing =
                        lock(&core.last_typed).is_some_and(|t| t.elapsed() < QUIET_AFTER_TYPING);
                    if !typing && last_save.elapsed() >= SAVE_EVERY && core.is_current(id) {
                        core.save_current();
                        last_save = Instant::now();
                    }
                    let started = Instant::now();
                    let (store, previous, rebase, volumes, recent) = {
                        let mut live = lock(&core.live);
                        let Some(l) = live.as_mut().filter(|l| l.id == id) else {
                            return;
                        };
                        // Paused: changes are applied, not published (IDX-049).
                        if core.paused.load(Ordering::Relaxed)
                            && !core.update_once.load(Ordering::Relaxed)
                        {
                            continue;
                        }
                        if !l.dirty {
                            // Nothing to update: Update Indexes is done.
                            core.update_once.store(false, Ordering::Relaxed);
                            if l.following == 0 && !l.watching {
                                return;
                            }
                            continue;
                        }
                        if typing {
                            continue;
                        }
                        l.dirty = false;
                        // Update Indexes is done once this publishes.
                        core.update_once.store(false, Ordering::Relaxed);
                        // Reclaim deleted ids once they are an eighth of all
                        // (the sort data is then built again).
                        let dead = l.store.len() - l.store.live_count();
                        if dead > 1024 && dead * 8 > l.store.len() {
                            let ids = l.store.compact();
                            for m in &mut l.maps {
                                m.remap(&ids);
                            }
                            crate::sources::remap(&mut l.sources, &ids);
                            l.recent = std::mem::take(&mut l.recent)
                                .into_iter()
                                .filter_map(|(e, t)| ids.get(e).map(|n| (n, t)))
                                .collect();
                        }
                        // A delta that grew too large is merged into new
                        // sort data; the change log then starts again from
                        // this copy, the new data's base.
                        let rebase = l.store.changes().is_none_or(|c| {
                            c.restructured() || c.count() > delta_limit(l.store.len())
                        });
                        let store = l.store.clone();
                        if rebase {
                            l.store.track_changes();
                        }
                        (
                            store,
                            l.sort.clone(),
                            rebase,
                            l.volumes.clone(),
                            Arc::new(l.recent.clone()),
                        )
                    };
                    // The changed entries as a delta on the last sort data;
                    // a build when the log cannot describe the changes.
                    let sort = previous
                        .and_then(|s| s.updated(&store))
                        .map(|s| if rebase { s.rebased(&store) } else { s })
                        .unwrap_or_else(|| SortIndex::build(&store));
                    if let Some(l) = lock(&core.live).as_mut().filter(|l| l.id == id) {
                        // Still valid if the writer changed meanwhile: then
                        // it is dirty and checked again next time.
                        l.sort = Some(sort.clone());
                    }
                    if !core.is_current(id) {
                        return;
                    }
                    *core.recent.write().unwrap_or_else(PoisonError::into_inner) = recent;
                    core.install_index(Index {
                        store,
                        sort,
                        partial: false,
                        saved_ms: None,
                        volumes,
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
        // An opened file list does not change with the index.
        if self.opened_list().is_none()
            && let Some(reply) = self.rerun()
        {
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

/// Now as a FILETIME.
pub fn now_filetime() -> u64 {
    gf_engine::source::crawler::filetime(SystemTime::now())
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

    fn request(text: &str, sort: &str, descending: bool) -> SearchRequest {
        SearchRequest {
            text: text.into(),
            sort: sort.into(),
            descending,
            ..SearchRequest::default()
        }
    }

    #[test]
    fn search_before_any_index_is_empty() {
        let core = Core::new();
        let r = core.search(&request("x", "name", false));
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

        let r = core.search(&request("report", "size", true));
        assert_eq!(r.count, 3);
        let rows = core.rows(r.view_id, 0, 10);
        assert!(!rows.stale);
        let names: Vec<&str> = rows.rows.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["reports", "report-2026.pdf", "Report-2025.pdf"]);
        // The matched text is marked in the name, whatever its case.
        for row in &rows.rows {
            assert_eq!(row.name_highlights, [[0, 6]]);
            assert!(row.path_highlights.is_empty());
        }
        assert_eq!(rows.rows[1].path, "T:\\docs\\reports");
        assert_eq!(rows.rows[1].size, Some(100));
        assert!(rows.rows[1].modified.unwrap() > 1_600_000_000_000);
        assert_eq!(
            core.full_path(r.view_id, 1).unwrap(),
            "T:\\docs\\reports\\report-2026.pdf"
        );

        // Typing on refines the previous results.
        let r2 = core.search(&request("report-", "name", false));
        assert!(r2.refined);
        assert_eq!(r2.count, 2);
        assert!(core.rows(r.view_id, 0, 10).stale);

        // The empty search lists everything; a drive's full path ends in `\`.
        let all = core.search(&request("", "path", false));
        assert_eq!(all.count, 8);
        let rows = core.rows(all.view_id, 0, 8).rows;
        assert!(rows.iter().all(|r| r.name_highlights.is_empty()));
        // Empty highlights are left out of the JSON.
        let json = serde_json::to_string(&rows[0]).unwrap();
        assert!(!json.contains("Highlights"), "{json}");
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
        assert_eq!(core.search(&request("report", "name", false)).count, 3);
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
        let mut req = request("Report", "name", false);
        req.match_case = true;
        assert_eq!(core.search(&req).count, 1);
        let mut req = request("docs mp3", "name", false);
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
        assert_eq!(r.sort, "dateModified");
        assert_eq!(
            r.sort_spec(),
            SortSpec::column(gf_engine::results::SortColumn::DateModified, true)
        );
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

    /// Serves drive T: with the records of `rec`, and changes from a channel.
    #[derive(Default)]
    struct FakeSource {
        /// Changes to hand out while following; without them following
        /// sends empty batches until it is stopped.
        changes: Mutex<Option<mpsc::Receiver<Vec<RecordChange>>>>,
        journal_id: u64,
        /// The oldest USN the journal holds.
        first_usn: i64,
        /// Where a scan leaves the journal.
        scan_usn: i64,
        /// The next follow ends with `JournalGone` at once.
        gone_once: AtomicBool,
        scans: AtomicU64,
        follows: Mutex<Vec<JournalStart>>,
    }

    impl FakeSource {
        fn new(journal_id: u64, changes: Option<mpsc::Receiver<Vec<RecordChange>>>) -> Self {
            Self {
                changes: Mutex::new(changes),
                journal_id,
                scan_usn: 1000,
                ..Self::default()
            }
        }

        fn scans(&self) -> u64 {
            self.scans.load(Ordering::Relaxed)
        }

        fn follows(&self) -> Vec<JournalStart> {
            lock(&self.follows).clone()
        }
    }

    impl VolumeSource for FakeSource {
        fn volumes(&self) -> Vec<SourceVolume> {
            vec![SourceVolume {
                letter: b'T',
                journal_id: self.journal_id,
                first_usn: self.first_usn,
                next_usn: 5000,
            }]
        }

        fn scan(
            &self,
            letter: u8,
            on_batch: &mut dyn FnMut(Vec<RecordState>),
        ) -> Result<JournalStart, String> {
            assert_eq!(letter, b'T');
            self.scans.fetch_add(1, Ordering::Relaxed);
            let mut root = rec(5, true, 5, "", 0);
            root.sequence = 5;
            on_batch(vec![
                root,
                rec(30, true, 5, "docs", 0),
                rec(31, false, 30, "report-2026.pdf", 100),
            ]);
            on_batch(vec![rec(32, false, 30, "notes.txt", 10)]);
            Ok(JournalStart {
                journal_id: self.journal_id,
                next_usn: self.scan_usn,
            })
        }

        fn follow(
            &self,
            _letter: u8,
            start: JournalStart,
            on_changes: &mut dyn FnMut(i64, Vec<RecordChange>) -> bool,
        ) -> Result<FollowEnd, String> {
            assert_eq!(start.journal_id, self.journal_id);
            lock(&self.follows).push(start);
            if self.gone_once.swap(false, Ordering::Relaxed) {
                return Ok(FollowEnd::JournalGone);
            }
            let mut usn = start.next_usn;
            let Some(rx) = lock(&self.changes).take() else {
                while on_changes(usn, Vec::new()) {
                    std::thread::sleep(Duration::from_millis(50));
                }
                return Ok(FollowEnd::Stopped);
            };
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
        let r = core.search(&request(text, "name", false));
        core.rows(r.view_id, 0, 100)
            .rows
            .into_iter()
            .map(|row| row.name)
            .collect()
    }

    #[test]
    fn reads_volumes_through_the_source_and_follows_changes() {
        let (tx, rx) = mpsc::channel();
        let source = Arc::new(FakeSource::new(9, Some(rx)));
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
        // Published with the changed entries as a delta on the scan's sort
        // data, not a new build.
        let index = core.index().unwrap();
        assert!(index.sort.delta_len() > 0);
        assert_eq!(
            SortedResults::everything(
                &index.store,
                &index.sort,
                gf_engine::results::SortColumn::Name,
                false
            )
            .rows(&index.store, 0, 10)
            .iter()
            .map(|r| r.name.as_str())
            .collect::<Vec<_>>(),
            SortedResults::everything(
                &index.store,
                &SortIndex::build(&index.store),
                gf_engine::results::SortColumn::Name,
                false
            )
            .rows(&index.store, 0, 10)
            .iter()
            .map(|r| r.name.as_str())
            .collect::<Vec<_>>()
        );

        // The source going away ends following; the index stays.
        drop(tx);
        wait_for(&core, "the end of following", |s| s.live_volumes == 0);
        assert_eq!(names(&core, "report").len(), 2);
    }

    #[test]
    fn roots_the_source_cannot_serve_are_crawled() {
        let dir = TempDir::new("mixed");
        let source = Arc::new(FakeSource::new(9, None));
        let core = Arc::new(Core::new().with_volume_source(source));
        let roots = vec![CrawlRoot {
            path: dir.0.clone(),
            name: "U:".into(),
        }];
        core.start_indexing(roots, false, |_| {});
        let s = wait_for(&core, "the crawl", |s| s.state == "ready");
        assert_eq!((s.source, s.indexed, s.live_volumes), ("crawl", 8, 0));
    }

    // ----- folder indexes, file lists and exclusions (M3.7) --------------------------

    fn extras_for(
        other: &TempDir,
        list: &std::path::Path,
        subfolders: bool,
        ex: &str,
        files: &str,
    ) -> IndexExtras {
        IndexExtras {
            folders: vec![FolderRoot {
                root: CrawlRoot {
                    path: other.0.clone(),
                    name: r"F:\Projects".into(),
                },
                subfolders,
                monitor: false,
                schedule: crate::sources::Schedule::Never,
            }],
            file_lists: vec![list.to_path_buf()],
            monitor_file_lists: false,
            monitored_volumes: Vec::new(),
            exclusions: gf_engine::index::exclude::Exclusions::parse(
                false, false, ex, "", "", files,
            )
            .unwrap(),
            columns: ColumnConfig::DEFAULT,
        }
    }

    fn file_list(tag: &str) -> PathBuf {
        let list = std::env::temp_dir().join(format!("gf-app-{tag}-{}.efu", std::process::id()));
        std::fs::write(
            &list,
            "Filename,Size\r\n\"Z:\\Archive\\old-report.pdf\",5\r\n",
        )
        .unwrap();
        list
    }

    #[test]
    fn folder_indexes_file_lists_and_exclusions_join_a_crawl() {
        let dir = TempDir::new("extras-vol");
        let other = TempDir::new("extras-folder");
        let list = file_list("extras-crawl");
        let core = Arc::new(Core::new());
        core.set_extras(extras_for(&other, &list, false, "music", "*.txt"));
        let roots = vec![CrawlRoot {
            path: dir.0.clone(),
            name: "T:".into(),
        }];
        core.start_indexing(roots, false, |_| {});
        wait_for(&core, "the crawl", |s| s.state == "ready");
        // The file list's entry, the volume's reports; the folder index
        // without subfolders has only its first level.
        assert_eq!(
            names(&core, "report"),
            [
                "reports",
                "old-report.pdf",
                "Report-2025.pdf",
                "report-2026.pdf"
            ]
        );
        assert_eq!(names(&core, "docs"), ["docs", "docs"]);
        assert!(names(&core, "song").is_empty(), "music is excluded");
        assert!(names(&core, "notes").is_empty(), "*.txt is excluded");
        let r = core.search(&request(r"F:\Projects\", "name", false));
        assert_eq!(r.count, 1, "only docs below the folder index");
        let _ = std::fs::remove_file(&list);
    }

    #[cfg(windows)]
    #[test]
    fn monitored_folders_and_file_lists_follow_their_changes() {
        let dir = TempDir::new("watch-vol");
        let other = TempDir::new("watch-folder");
        let list = file_list("watch");
        let core = Arc::new(Core::new());
        let mut extras = extras_for(&other, &list, true, "", "*.tmp");
        extras.folders[0].monitor = true;
        extras.monitor_file_lists = true;
        core.set_extras(extras);
        let roots = vec![CrawlRoot {
            path: dir.0.clone(),
            name: "T:".into(),
        }];
        core.start_indexing(roots, false, |_| {});
        wait_for(&core, "the crawl", |s| s.state == "ready");
        assert!(names(&core, "fresh").is_empty());
        std::fs::write(other.0.join("fresh-notes.md"), "x").unwrap();
        std::fs::write(other.0.join("fresh-scratch.tmp"), "x").unwrap();
        wait_names(&core, "fresh", &["fresh-notes.md"]);
        std::fs::write(
            &list,
            "Filename,Size\r\n\"Z:\\Archive\\new-report.pdf\",5\r\n",
        )
        .unwrap();
        wait_names(&core, "-report", &["new-report.pdf"]);
        // The volume and the folder index are untouched.
        assert_eq!(names(&core, "docs"), ["docs", "docs"]);
        let _ = std::fs::remove_file(&list);
    }

    #[test]
    fn an_opened_file_list_is_searched_in_place_of_the_index() {
        let dir = TempDir::new("open-list");
        let list = file_list("open-list");
        let core = Arc::new(Core::new());
        core.start_indexing(
            vec![CrawlRoot {
                path: dir.0.clone(),
                name: "T:".into(),
            }],
            false,
            |_| {},
        );
        wait_for(&core, "the crawl", |s| s.state == "ready");
        assert!(names(&core, "old-report").is_empty());
        assert!(core.open_file_list(&dir.0.join("missing.efu")).is_err());
        assert_eq!(
            core.open_file_list(&list).unwrap(),
            3,
            "Z:, Archive, the file"
        );
        assert_eq!(names(&core, "report"), ["old-report.pdf"]);
        assert_eq!(
            core.status().file_list,
            Some(list.to_string_lossy().into_owned())
        );
        assert!(core.close_file_list());
        assert!(!core.close_file_list());
        assert_eq!(core.status().file_list, None);
        assert!(names(&core, "report").contains(&"report-2026.pdf".to_owned()));
        let _ = std::fs::remove_file(&list);
    }

    #[test]
    fn rescan_now_reads_a_scheduled_folder_again() {
        let dir = TempDir::new("rescan-vol");
        let other = TempDir::new("rescan-folder");
        let list = file_list("rescan");
        let core = Arc::new(Core::new());
        let mut extras = extras_for(&other, &list, true, "", "");
        extras.folders[0].schedule = crate::sources::Schedule::Every { seconds: 86_400 };
        core.set_extras(extras);
        let roots = vec![CrawlRoot {
            path: dir.0.clone(),
            name: "T:".into(),
        }];
        assert_eq!(core.rescan(None), 0, "no live index yet");
        core.start_indexing(roots, false, |_| {});
        wait_for(&core, "the crawl", |s| s.state == "ready");
        std::fs::write(other.0.join("later-notes.md"), "x").unwrap();
        std::thread::sleep(Duration::from_millis(600));
        assert!(names(&core, "later").is_empty(), "not watched");
        assert_eq!(core.rescan(Some(r"F:\Projects\")), 1);
        wait_names(&core, "later", &["later-notes.md"]);
        assert_eq!(core.rescan(Some(r"Q:\Elsewhere")), 0);
        assert_eq!(core.rescan(None), 2, "the folder index and the file list");
        wait_names(&core, "old-report", &["old-report.pdf"]);
        let _ = std::fs::remove_file(&list);
    }

    #[test]
    fn live_changes_fill_the_journal_and_recent_changes_and_can_pause() {
        let (tx, rx) = mpsc::channel();
        let source = Arc::new(FakeSource::new(9, Some(rx)));
        let core = Arc::new(Core::new().with_volume_source(source));
        core.start_indexing(vec![CrawlRoot::drive('T')], false, |_| {});
        wait_for(&core, "following", |s| {
            s.state == "ready" && s.live_volumes == 1
        });
        assert!(core.journal().is_empty());
        tx.send(vec![RecordChange::Upsert(rec(
            43,
            false,
            30,
            "fresh.pdf",
            1,
        ))])
        .unwrap();
        wait_names(&core, "fresh", &["fresh.pdf"]);
        let rows = core.journal().query("", "", 10);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].action, "File Create");
        assert!(rows[0].path.ends_with(r"\fresh.pdf"), "{}", rows[0].path);
        assert_eq!(core.recent_for(&core.index().unwrap()).len(), 1);
        // Paused: applied (counted) but not published until Update.
        core.set_paused(true);
        assert!(core.status().paused);
        tx.send(vec![RecordChange::Upsert(rec(
            43,
            false,
            30,
            "renamed.pdf",
            1,
        ))])
        .unwrap();
        wait_for(&core, "the rename", |s| s.live_changes == 2);
        std::thread::sleep((QUIET_AFTER_TYPING + PUBLISH_EVERY) * 3);
        assert_eq!(names(&core, "fresh"), ["fresh.pdf"], "not published");
        assert_eq!(core.journal().query("File Rename", "", 10).len(), 1);
        core.update_now();
        wait_names(&core, "renamed", &["renamed.pdf"]);
        core.set_paused(false);
        tx.send(vec![RecordChange::Remove(
            gf_engine::source::ntfs::FileReference {
                record: 43,
                sequence: 1,
            },
        )])
        .unwrap();
        wait_names(&core, "renamed", &[]);
        let gone = core.journal().query("File Delete", "", 10);
        assert!(gone[0].path.ends_with(r"\renamed.pdf"), "{gone:?}");
        // Off: nothing more is logged.
        core.user().settings.set("journal", "0");
        tx.send(vec![RecordChange::Upsert(rec(
            44,
            false,
            30,
            "quiet.pdf",
            1,
        ))])
        .unwrap();
        wait_names(&core, "quiet", &["quiet.pdf"]);
        assert_eq!(core.journal().len(), 3);
        drop(tx);
    }

    #[test]
    fn served_volumes_get_extras_and_excluded_changes_stay_out() {
        let other = TempDir::new("extras-served");
        let list = file_list("extras-served");
        let (tx, rx) = mpsc::channel();
        let source = Arc::new(FakeSource::new(9, Some(rx)));
        let core = Arc::new(Core::new().with_volume_source(source));
        core.set_extras(extras_for(&other, &list, true, "", "*.tmp"));
        core.start_indexing(vec![CrawlRoot::drive('T')], false, |_| {});
        let s = wait_for(&core, "the scan", |s| {
            s.state == "ready" && s.live_volumes == 1
        });
        assert_eq!(s.source, "service");
        assert_eq!(
            names(&core, "report"),
            [
                "reports",
                "old-report.pdf",
                "Report-2025.pdf",
                "report-2026.pdf",
                "report-2026.pdf"
            ]
        );
        assert_eq!(names(&core, "song"), ["song.mp3"]);
        tx.send(vec![
            RecordChange::Upsert(rec(41, false, 30, "scratch.tmp", 1)),
            RecordChange::Upsert(rec(42, false, 30, "kept.pdf", 1)),
        ])
        .unwrap();
        // The excluded file counts as nothing: it was never in the index.
        wait_for(&core, "the changes", |s| s.live_changes == 1);
        let start = Instant::now();
        while names(&core, "kept") != ["kept.pdf"] {
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::sleep(QUIET_AFTER_TYPING + PUBLISH_EVERY);
        }
        assert!(names(&core, "scratch").is_empty());
        drop(tx);
        let _ = std::fs::remove_file(&list);
    }

    // ----- replaying the journal at start (M1.7) ----------------------------------------

    /// A snapshot path, removed with its backup before and after the test.
    struct SnapFile(PathBuf);

    impl SnapFile {
        fn new(tag: &str) -> Self {
            let f = std::env::temp_dir().join(format!("gf-app-{tag}-{}.gfdb", std::process::id()));
            let s = Self(f);
            s.remove();
            s
        }

        fn remove(&self) {
            let _ = std::fs::remove_file(&self.0);
            let _ = std::fs::remove_file(gf_engine::index::snapshot::backup_path(&self.0));
        }
    }

    impl Drop for SnapFile {
        fn drop(&mut self) {
            self.remove();
        }
    }

    /// Starts like the app does (snapshot, then the source) and waits until
    /// the index is followed; then makes sure it is saved.
    fn start_with(file: &SnapFile, source: Arc<FakeSource>) -> Arc<Core> {
        let core = Arc::new(Core::with_snapshot(file.0.clone()).with_volume_source(source.clone()));
        core.start_indexing(vec![CrawlRoot::drive('T')], true, |_| {});
        // Live as soon as the follower is counted; its thread asks the
        // source a moment later.
        wait_for(&core, "following", |s| {
            s.state == "ready" && s.live_volumes == 1 && !source.follows().is_empty()
        });
        // The indexer saves a fresh read itself; this waits for that save
        // (or does it), so the next start finds the file.
        core.save_current();
        core
    }

    /// Searches until `text` finds `want` (published changes).
    fn wait_names(core: &Core, text: &str, want: &[&str]) {
        let start = Instant::now();
        while names(core, text) != want {
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "{:?}",
                names(core, text)
            );
            std::thread::sleep(QUIET_AFTER_TYPING + PUBLISH_EVERY);
        }
    }

    #[test]
    fn replaying_reads_the_folder_indexes_again() {
        let file = SnapFile::new("replay-extras");
        let other = TempDir::new("replay-extras");
        let list = file_list("replay-extras");
        // A list whose root is named like the served volume: replaying must
        // replace it, not keep it as part of the volume.
        let twin =
            std::env::temp_dir().join(format!("gf-app-replay-twin-{}.efu", std::process::id()));
        std::fs::write(&twin, "Filename\r\n\"T:\\listed-twin.pdf\"\r\n").unwrap();
        let with_twin = || {
            let mut e = extras_for(&other, &list, true, "", "");
            e.file_lists.push(twin.clone());
            e
        };
        let start = |extras: IndexExtras| {
            let source = Arc::new(FakeSource::new(9, None));
            let core =
                Arc::new(Core::with_snapshot(file.0.clone()).with_volume_source(source.clone()));
            core.set_extras(extras);
            core.start_indexing(vec![CrawlRoot::drive('T')], true, |_| {});
            wait_for(&core, "following", |s| {
                s.state == "ready" && s.live_volumes == 1
            });
            core.save_current();
            (core, source)
        };
        let (core, _) = start(with_twin());
        assert_eq!(names(&core, "song"), ["song.mp3"]);
        assert_eq!(names(&core, "twin"), ["listed-twin.pdf"]);
        drop(core);
        // The folder changed while Glass Finder was not running; the next
        // start replays the volume and reads the folder again.
        std::fs::write(other.0.join("music").join("new-song.mp3"), b"x").unwrap();
        let (core, source) = start(with_twin());
        assert_eq!(source.scans(), 0);
        assert!(core.status().replay);
        assert_eq!(names(&core, "song"), ["new-song.mp3", "song.mp3"]);
        assert_eq!(
            names(&core, "old-report"),
            ["old-report.pdf"],
            "the file list once"
        );
        assert_eq!(
            names(&core, "twin"),
            ["listed-twin.pdf"],
            "the twin list once"
        );
        drop(core);
        // Without extras the saved folder index is dropped.
        let (core, _) = start(IndexExtras::default());
        assert!(names(&core, "song").is_empty());
        assert!(names(&core, "twin").is_empty());
        assert_eq!(names(&core, "report"), ["report-2026.pdf"]);
        let _ = std::fs::remove_file(&list);
        let _ = std::fs::remove_file(&twin);
    }

    #[test]
    fn starts_by_replaying_the_journal_from_the_saved_checkpoint() {
        let file = SnapFile::new("replay");
        // First start: nothing saved, so the volume is read, then saved.
        let (tx, rx) = mpsc::channel();
        let first = Arc::new(FakeSource::new(9, Some(rx)));
        let core = start_with(&file, first.clone());
        assert_eq!(first.scans(), 1);
        assert!(!core.status().replay);
        // A change arrives and is published; exiting saves it with the
        // journal position after it.
        tx.send(vec![RecordChange::Upsert(rec(
            40,
            false,
            30,
            "report-2027.pdf",
            7,
        ))])
        .unwrap();
        wait_names(&core, "report", &["report-2026.pdf", "report-2027.pdf"]);
        assert!(core.save_current().is_some());
        assert_eq!(core.save_current(), None, "nothing changed since");
        drop(tx);
        let saved = gf_engine::index::snapshot::load(&file.0).unwrap();
        assert_eq!(saved.volumes[0].usn_journal_id, 9);
        assert_eq!(saved.volumes[0].checkpoint_usn, 1001);

        // Next start: the saved index, followed from its checkpoint, no scan.
        let (tx, rx) = mpsc::channel();
        let second = Arc::new(FakeSource::new(9, Some(rx)));
        let core = start_with(&file, second.clone());
        let s = core.status();
        assert_eq!(second.scans(), 0);
        assert!(s.replay);
        assert_eq!((s.source, s.indexed), ("service", 5));
        assert_eq!(
            second.follows(),
            [JournalStart {
                journal_id: 9,
                next_usn: 1001
            }]
        );
        assert_eq!(
            names(&core, "report"),
            ["report-2026.pdf", "report-2027.pdf"]
        );
        // The record maps rebuilt from the snapshot take further changes.
        tx.send(vec![
            RecordChange::Upsert(rec(41, false, 30, "report-2028.pdf", 1)),
            RecordChange::Remove(fref(40, 1)),
            RecordChange::Upsert(rec(31, false, 30, "renamed.pdf", 100)),
        ])
        .unwrap();
        wait_for(&core, "the changes", |s| s.live_changes == 3);
        wait_names(&core, "pdf", &["renamed.pdf", "report-2028.pdf"]);
        assert_eq!(core.status().indexed, 5);
    }

    #[test]
    fn a_new_journal_or_a_lost_checkpoint_reads_the_volume_again() {
        let file = SnapFile::new("rescan");
        let first = Arc::new(FakeSource::new(9, None));
        start_with(&file, first.clone());
        assert_eq!(first.scans(), 1);

        // The journal was deleted and created again: another id.
        let other = Arc::new(FakeSource::new(10, None));
        let core = start_with(&file, other.clone());
        assert_eq!(other.scans(), 1);
        assert!(!core.status().replay);
        assert_eq!(
            other.follows(),
            [JournalStart {
                journal_id: 10,
                next_usn: 1000
            }]
        );
        let saved = gf_engine::index::snapshot::load(&file.0).unwrap();
        assert_eq!(saved.volumes[0].usn_journal_id, 10);

        // Same journal, but it no longer holds the saved position.
        let moved = Arc::new(FakeSource {
            first_usn: 2000,
            scan_usn: 2500,
            ..FakeSource::new(10, None)
        });
        let core = start_with(&file, moved.clone());
        assert_eq!(moved.scans(), 1);
        assert!(!core.status().replay);
        assert_eq!(moved.follows()[0].next_usn, 2500);
    }

    #[test]
    fn a_journal_gone_while_replaying_reads_the_volume_again() {
        let file = SnapFile::new("gone");
        start_with(&file, Arc::new(FakeSource::new(9, None)));

        // The volume list still shows the position, but following finds it
        // gone (the journal wrapped in between): the volume is read again.
        let gone = Arc::new(FakeSource {
            scan_usn: 3000,
            ..FakeSource::new(9, None)
        });
        gone.gone_once.store(true, Ordering::Relaxed);
        let core = Arc::new(Core::with_snapshot(file.0.clone()).with_volume_source(gone.clone()));
        core.start_indexing(vec![CrawlRoot::drive('T')], true, |_| {});
        let s = wait_for(&core, "the new read", |s| {
            s.state == "ready"
                && s.live_volumes == 1
                && gone.scans() == 1
                && gone.follows().len() == 2
        });
        assert!(!s.replay);
        assert_eq!(s.indexed, 4);
        let starts: Vec<i64> = gone.follows().iter().map(|j| j.next_usn).collect();
        assert_eq!(starts, [1000, 3000]);
    }

    #[test]
    fn a_crawled_snapshot_is_not_replayed() {
        let file = SnapFile::new("crawled");
        let dir = TempDir::new("crawled");
        let core = Arc::new(Core::with_snapshot(file.0.clone()));
        let roots = vec![CrawlRoot {
            path: dir.0.clone(),
            name: "T:".into(),
        }];
        core.start_indexing(roots, true, |_| {});
        wait_for(&core, "the crawl", |s| s.state == "ready");
        let start = Instant::now();
        while !file.0.exists() {
            assert!(start.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(20));
        }
        // Volume records without a journal: the service reads the volume.
        let source = Arc::new(FakeSource::new(9, None));
        let core = start_with(&file, source.clone());
        assert_eq!(source.scans(), 1);
        assert!(!core.status().replay);
    }
}
