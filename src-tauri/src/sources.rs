//! The extra sources of an index (M3.7): volumes the volume source does not
//! serve, folder indexes and file lists. Each source knows its roots in the
//! live store, so it can be read again on its own when a watcher reports a
//! change, when its schedule is due, or on Rescan Now (M3.7b, IDX-021 to
//! IDX-023, IDX-031).

use crate::core::IndexExtras;
use gf_engine::index::exclude;
use gf_engine::index::store::{EntryId, IdMap, Store};
use gf_engine::source::crawler::{CrawlOptions, CrawlProgress, CrawlRoot, crawl};
use serde::Serialize;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

/// When a source is read again besides at each indexing run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "type")]
pub enum Schedule {
    /// Only at runs, on changes and on Rescan Now.
    #[default]
    Never,
    /// Every day at a local time (minutes after midnight).
    Daily { minute: u32 },
    /// Every so many seconds.
    Every { seconds: u64 },
}

impl Schedule {
    /// From Everything's per-folder values: `type` 0 never, 1 daily at
    /// `at` (`HH:MM`), 2 every `interval` minutes (`unit` 0) or hours
    /// (`unit` 1) (D-057).
    pub fn parse(kind: &str, at: &str, interval: &str, unit: &str) -> Self {
        match kind.trim() {
            "1" => {
                let (h, m) = at.trim().split_once(':').unwrap_or(("3", "0"));
                let h: u32 = h.trim().parse().unwrap_or(3).min(23);
                let m: u32 = m.trim().parse().unwrap_or(0).min(59);
                Self::Daily { minute: h * 60 + m }
            }
            "2" => {
                let n: u64 = interval.trim().parse().unwrap_or(1).max(1);
                Self::Every {
                    seconds: if unit.trim() == "0" { n * 60 } else { n * 3600 },
                }
            }
            _ => Self::Never,
        }
    }

    /// Whether a read is due at `now` (Unix seconds) when the last one was
    /// at `last`; `offset` is the local time's offset from UTC in seconds.
    pub fn due(self, last: i64, now: i64, offset: i64) -> bool {
        match self {
            Self::Never => false,
            Self::Every { seconds } => now - last >= i64::try_from(seconds).unwrap_or(i64::MAX),
            Self::Daily { minute } => {
                // The latest occurrence of the time at or before now.
                let local = now + offset;
                let day = local.div_euclid(86_400) * 86_400;
                let mut at = day + i64::from(minute) * 60 - offset;
                if at > now {
                    at -= 86_400;
                }
                last < at
            }
        }
    }
}

/// Which source a root comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SourceKey {
    /// A crawled root (volume or folder index), by its name in lower case.
    Root(String),
    /// A file list.
    List(PathBuf),
}

/// One extra source of the live index.
#[derive(Clone, Debug)]
pub struct Source {
    pub key: SourceKey,
    /// Its roots in the live store.
    pub roots: Vec<EntryId>,
    /// What to crawl; `None` for a file list.
    pub crawl: Option<CrawlRoot>,
    /// Folders below the first level too.
    pub subfolders: bool,
    /// Follow changes with a watcher.
    pub monitor: bool,
    pub schedule: Schedule,
    /// When it was last read (Unix seconds).
    pub last_scan: i64,
    /// When a watcher last reported a change still to read.
    pub pending: Option<Instant>,
    /// How long the last read took.
    pub took: Duration,
    /// When the last read ended.
    pub last_end: Option<Instant>,
    /// Rescan Now asked for it.
    pub forced: bool,
}

impl Source {
    /// Whether anything reads it again besides indexing runs.
    pub fn live(&self) -> bool {
        self.monitor || self.schedule != Schedule::Never
    }

    /// The folder a watcher watches, recursively or not.
    pub fn watch_target(&self) -> Option<(PathBuf, bool)> {
        if !self.monitor {
            return None;
        }
        match (&self.key, &self.crawl) {
            (SourceKey::Root(_), Some(c)) => Some((c.path.clone(), self.subfolders)),
            (SourceKey::List(p), _) => p.parent().map(|d| (d.to_path_buf(), false)),
            _ => None,
        }
    }

    /// Whether a changed path (relative to the watched folder) concerns it:
    /// any change for a folder, the list's own file for a list.
    pub fn concerns(&self, changed: &std::path::Path) -> bool {
        match &self.key {
            SourceKey::Root(_) => true,
            SourceKey::List(p) => p
                .file_name()
                .zip(changed.file_name())
                .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b)),
        }
    }

    /// Whether a change waits long enough: a second of quiet and at least
    /// four times the last read's duration (at least two seconds) since the
    /// last read ended, so a busy folder is not read without end.
    pub fn change_due(&self, now: Instant, since_last: Duration) -> bool {
        self.pending.is_some_and(|p| {
            now.duration_since(p) >= Duration::from_secs(1)
                && since_last >= (self.took * 4).max(Duration::from_secs(2))
        })
    }
}

/// The sources of a run: the crawled volumes, the folder indexes and the
/// file lists, without roots yet.
pub fn sources_for(extras: &IndexExtras, volumes: &[CrawlRoot], now: i64) -> Vec<Source> {
    let base = |key, crawl, subfolders, monitor, schedule| Source {
        key,
        roots: Vec::new(),
        crawl,
        subfolders,
        monitor,
        schedule,
        last_scan: now,
        pending: None,
        took: Duration::ZERO,
        last_end: None,
        forced: false,
    };
    let mut out: Vec<Source> = volumes
        .iter()
        .map(|v| {
            let monitor = extras
                .monitored_volumes
                .iter()
                .any(|m| m.eq_ignore_ascii_case(&v.name));
            base(
                SourceKey::Root(v.name.to_lowercase()),
                Some(v.clone()),
                true,
                monitor,
                Schedule::Never,
            )
        })
        .collect();
    out.extend(extras.folders.iter().map(|f| {
        base(
            SourceKey::Root(f.root.name.to_lowercase()),
            Some(f.root.clone()),
            f.subfolders,
            f.monitor,
            f.schedule,
        )
    }));
    out.extend(extras.file_lists.iter().map(|p| {
        base(
            SourceKey::List(p.clone()),
            None,
            true,
            extras.monitor_file_lists,
            Schedule::Never,
        )
    }));
    out
}

/// Depth limits for folder indexes without subfolders, then exclusions, on
/// a crawled store.
pub fn prepare(store: &mut Store, sources: &[Source], extras: &IndexExtras) {
    let flat: Vec<String> = sources
        .iter()
        .filter(|s| !s.subfolders)
        .filter_map(|s| match &s.key {
            SourceKey::Root(n) => Some(n.clone()),
            SourceKey::List(_) => None,
        })
        .collect();
    if !flat.is_empty() {
        exclude::limit_depth(store, 1, |n| flat.contains(&n.to_lowercase()));
    }
    exclude::apply(store, &extras.exclusions);
}

/// Crawls the crawled sources picked by `which` in one crawl.
pub fn crawl_sources(
    sources: &[&Source],
    extras: &IndexExtras,
    cancel: &AtomicBool,
) -> Option<Store> {
    let roots: Vec<CrawlRoot> = sources.iter().filter_map(|s| s.crawl.clone()).collect();
    if roots.is_empty() {
        return None;
    }
    let options = CrawlOptions {
        columns: extras.build_columns(),
        ..CrawlOptions::default()
    };
    let mut store = crawl(&roots, &options, &CrawlProgress::default(), cancel, |_| {})
        .ok()?
        .store;
    let owned: Vec<Source> = sources.iter().map(|s| (*s).clone()).collect();
    prepare(&mut store, &owned, extras);
    Some(store)
}

/// Reads a file list with the exclusions applied.
pub fn read_list(path: &std::path::Path, extras: &IndexExtras) -> Option<Store> {
    let options = gf_engine::efu::EfuReadOptions {
        columns: extras.build_columns(),
        base_dir: None,
    };
    match gf_engine::efu::read_efu_file(path, &options) {
        Ok(Ok((mut s, _))) => {
            exclude::apply(&mut s, &extras.exclusions);
            Some(s)
        }
        Ok(Err(e)) => {
            eprintln!("Glass Finder: file list {}: {e:?}", path.display());
            None
        }
        Err(e) => {
            eprintln!("Glass Finder: file list {}: {e}", path.display());
            None
        }
    }
}

/// Grafts `part` into `store` and gives each new root to the source it
/// belongs to: by name for crawled roots, all of them to `list` for a file
/// list.
pub fn attach(
    store: &mut Store,
    part: &Store,
    sources: &mut [Source],
    list: Option<&std::path::Path>,
) {
    match exclude::graft(store, part) {
        Ok(g) => {
            for (name, id) in g.roots {
                let key = match list {
                    Some(p) => SourceKey::List(p.to_path_buf()),
                    None => SourceKey::Root(name.to_lowercase()),
                };
                if let Some(s) = sources.iter_mut().find(|s| s.key == key) {
                    s.roots.push(id);
                }
            }
        }
        Err(e) => eprintln!("Glass Finder: adding folder indexes and file lists: {e:?}"),
    }
}

/// Reads every source into `store`.
pub fn read_all(
    store: &mut Store,
    sources: &mut [Source],
    extras: &IndexExtras,
    cancel: &AtomicBool,
) {
    let crawled: Vec<&Source> = sources.iter().filter(|s| s.crawl.is_some()).collect();
    if let Some(part) = crawl_sources(&crawled, extras, cancel) {
        attach(store, &part, sources, None);
    }
    read_lists(store, sources, extras);
}

/// Reads the file lists among the sources into `store`.
pub fn read_lists(store: &mut Store, sources: &mut [Source], extras: &IndexExtras) {
    let lists: Vec<PathBuf> = sources
        .iter()
        .filter_map(|s| match &s.key {
            SourceKey::List(p) => Some(p.clone()),
            SourceKey::Root(_) => None,
        })
        .collect();
    for p in lists {
        if let Some(part) = read_list(&p, extras) {
            attach(store, &part, sources, Some(&p));
        }
    }
}

/// The roots of the sources already in a crawled store (a crawl of the
/// volumes and folder indexes together), found by name.
pub fn claim(store: &Store, sources: &mut [Source]) {
    for r in store.roots() {
        let key = SourceKey::Root(store.name(r).to_string_lossy().to_lowercase());
        if let Some(s) = sources.iter_mut().find(|s| s.key == key) {
            s.roots.push(r);
        }
    }
}

/// The sources' roots after a compaction.
pub fn remap(sources: &mut [Source], ids: &IdMap) {
    for s in sources {
        s.roots = s.roots.iter().filter_map(|&r| ids.get(r)).collect();
    }
}

/// Reads one source again into `store`: its old roots go, the new ones
/// come. The read happens before, outside any lock: `part` is its result.
pub fn replace(store: &mut Store, source: &mut Source, part: &Store) {
    for r in std::mem::take(&mut source.roots) {
        if store.is_live(r) {
            let _ = store.delete_subtree(r);
        }
    }
    let list = match &source.key {
        SourceKey::List(p) => Some(p.clone()),
        SourceKey::Root(_) => None,
    };
    attach(store, part, std::slice::from_mut(source), list.as_deref());
}

/// Reads one source (outside the lock).
pub fn read_one(source: &Source, extras: &IndexExtras, cancel: &AtomicBool) -> Option<Store> {
    match &source.key {
        SourceKey::List(p) => read_list(p, extras),
        SourceKey::Root(_) => crawl_sources(&[source], extras, cancel),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schedules_parse_and_fall_due() {
        assert_eq!(Schedule::parse("0", "", "", ""), Schedule::Never);
        assert_eq!(
            Schedule::parse("1", "03:30", "", ""),
            Schedule::Daily { minute: 210 }
        );
        assert_eq!(
            Schedule::parse("2", "", "15", "0"),
            Schedule::Every { seconds: 900 }
        );
        assert_eq!(
            Schedule::parse("2", "", "2", "1"),
            Schedule::Every { seconds: 7200 }
        );
        let every = Schedule::Every { seconds: 900 };
        assert!(!every.due(1000, 1899, 0));
        assert!(every.due(1000, 1900, 0));
        // Daily at 03:00 local, UTC+1: 02:00 UTC.
        let daily = Schedule::Daily { minute: 180 };
        let day = 20_000 * 86_400;
        assert!(
            !daily.due(day + 3600, day + 7199, 3600),
            "before 03:00 local, after yesterday's run"
        );
        assert!(
            daily.due(day + 3600, day + 7200, 3600),
            "03:00 local reached"
        );
        assert!(
            !daily.due(day + 7300, day + 80_000, 3600),
            "already run today"
        );
        assert!(
            daily.due(day - 86_400 * 3, day + 100, 3600),
            "missed runs: due at once"
        );
        assert!(!Schedule::Never.due(0, i64::MAX / 2, 0));
    }

    #[test]
    fn changes_wait_for_quiet_and_lists_watch_their_file() {
        let mut s = sources_for(
            &IndexExtras {
                file_lists: vec![PathBuf::from(r"D:\lists\a.efu")],
                monitor_file_lists: true,
                ..IndexExtras::default()
            },
            &[],
            0,
        )
        .remove(0);
        assert_eq!(s.watch_target(), Some((PathBuf::from(r"D:\lists"), false)));
        assert!(s.concerns(std::path::Path::new("A.EFU")));
        assert!(!s.concerns(std::path::Path::new("b.efu")));
        let t = Instant::now();
        s.pending = Some(t);
        s.took = Duration::from_secs(1);
        assert!(!s.change_due(t + Duration::from_millis(500), Duration::from_secs(60)));
        assert!(
            !s.change_due(t + Duration::from_secs(2), Duration::from_secs(3)),
            "4 x the last read"
        );
        assert!(s.change_due(t + Duration::from_secs(2), Duration::from_secs(4)));
    }
}
