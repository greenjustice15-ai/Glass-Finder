//! Search history (`Search History.csv`, HIST-001 to HIST-005) and run
//! history (`Run History.csv`, HIST-006 to HIST-008).
//!
//! Dates are FILETIMEs (100 ns since 1601, UTC), as Everything writes them.

use super::{Table, number, text};
use std::collections::HashMap;

/// 100 ns ticks in a day.
const DAY: u64 = 864_000_000_000;

/// One search in the history.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchRecord {
    /// The search text.
    pub search: String,
    /// How often it was searched.
    pub count: u64,
    /// When it was last searched (FILETIME).
    pub last: u64,
}

/// The search history, oldest first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchHistory(pub Vec<SearchRecord>);

/// How [`SearchHistory::sorted`] orders the list (Options > History, HIST-004).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HistoryOrder {
    /// By the search text, ignoring case.
    Search,
    /// Most searched first.
    Count,
    /// Most recent first.
    #[default]
    Date,
}

impl SearchHistory {
    /// Reads `Search History.csv` (`Search`, `Search Count`, `Last Search Date`).
    pub fn read(data: &[u8]) -> Self {
        let t = Table::read(data);
        let Some(search) = t.column(&["Search", "Search Text"]) else {
            return Self::default();
        };
        let count = t.column(&["Search Count", "Count"]);
        let last = t.column(&["Last Search Date", "Date", "Date Searched"]);
        Self(
            t.rows
                .iter()
                .map(|r| SearchRecord {
                    search: text(r, Some(search)),
                    count: number(r, count).max(1),
                    last: number(r, last),
                })
                .filter(|r| !r.search.is_empty())
                .collect(),
        )
    }

    /// Writes `Search History.csv`.
    pub fn write(&self) -> Vec<u8> {
        Table {
            header: ["Search", "Search Count", "Last Search Date"]
                .map(str::to_owned)
                .to_vec(),
            rows: self
                .0
                .iter()
                .map(|r| vec![r.search.clone(), r.count.to_string(), r.last.to_string()])
                .collect(),
        }
        .write(&[0])
    }

    /// Records a search (HIST-001): a known search counts once more and
    /// moves to the end; blank searches are not recorded.
    pub fn record(&mut self, search: &str, now: u64) {
        if search.trim().is_empty() {
            return;
        }
        let count = match self.0.iter().position(|r| r.search == search) {
            Some(i) => self.0.remove(i).count + 1,
            None => 1,
        };
        self.0.push(SearchRecord {
            search: search.to_owned(),
            count,
            last: now,
        });
    }

    /// Drops searches older than `keep_days` (HIST-002); 0 keeps everything.
    pub fn prune(&mut self, now: u64, keep_days: u32) {
        if keep_days == 0 {
            return;
        }
        let oldest = now.saturating_sub(u64::from(keep_days) * DAY);
        self.0.retain(|r| r.last >= oldest);
    }

    /// The history in `order`.
    pub fn sorted(&self, order: HistoryOrder) -> Vec<SearchRecord> {
        let mut v = self.0.clone();
        match order {
            HistoryOrder::Search => v.sort_by_cached_key(|r| r.search.to_lowercase()),
            HistoryOrder::Count => {
                v.sort_by(|a, b| b.count.cmp(&a.count).then(b.last.cmp(&a.last)))
            }
            HistoryOrder::Date => v.sort_by_key(|r| std::cmp::Reverse(r.last)),
        }
        v
    }

    /// Suggestions for the text typed so far (HIST-003): searches that start
    /// with it (case ignored) and are longer, most searched first, then the
    /// most recent; at most `limit`. Empty text suggests the most recent.
    pub fn suggestions(&self, typed: &str, limit: usize) -> Vec<String> {
        let typed_l = typed.to_lowercase();
        let mut v: Vec<&SearchRecord> = self
            .0
            .iter()
            .filter(|r| r.search.to_lowercase().starts_with(&typed_l) && r.search != typed)
            .collect();
        if typed.is_empty() {
            v.sort_by_key(|r| std::cmp::Reverse(r.last));
        } else {
            v.sort_by(|a, b| b.count.cmp(&a.count).then(b.last.cmp(&a.last)));
        }
        v.into_iter()
            .take(limit)
            .map(|r| r.search.clone())
            .collect()
    }
}

/// One file or folder in the run history.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RunRecord {
    /// Its full path.
    pub path: String,
    /// How often it was opened.
    pub count: u64,
    /// When it was last opened (FILETIME).
    pub last: u64,
}

/// The run history, keyed by [`path_key`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RunHistory {
    records: HashMap<String, RunRecord>,
}

/// A path as the run history compares it: lower case, `/` as `\`, without
/// a trailing `\` (so `C:\` is `c:`).
pub fn path_key(path: &str) -> String {
    let p = path.replace('/', "\\").to_lowercase();
    p.trim_end_matches('\\').to_owned()
}

impl RunHistory {
    /// Reads `Run History.csv` (`Filename`, `Run Count`, `Last Run Date`).
    pub fn read(data: &[u8]) -> Self {
        let t = Table::read(data);
        let mut h = Self::default();
        let Some(path) = t.column(&["Filename", "Full Path", "Path"]) else {
            return h;
        };
        let count = t.column(&["Run Count", "Count"]);
        let last = t.column(&["Last Run Date", "Date Run", "Date"]);
        for r in &t.rows {
            let rec = RunRecord {
                path: text(r, Some(path)),
                count: number(r, count),
                last: number(r, last),
            };
            if !rec.path.is_empty() && rec.count > 0 {
                h.records.insert(path_key(&rec.path), rec);
            }
        }
        h
    }

    /// Writes `Run History.csv`, most run first.
    pub fn write(&self) -> Vec<u8> {
        Table {
            header: ["Filename", "Run Count", "Last Run Date"]
                .map(str::to_owned)
                .to_vec(),
            rows: self
                .list()
                .into_iter()
                .map(|r| vec![r.path, r.count.to_string(), r.last.to_string()])
                .collect(),
        }
        .write(&[0])
    }

    /// Every record, most run first, then the most recent, then by path.
    pub fn list(&self) -> Vec<RunRecord> {
        let mut v: Vec<RunRecord> = self.records.values().cloned().collect();
        v.sort_by(|a, b| {
            b.count
                .cmp(&a.count)
                .then(b.last.cmp(&a.last))
                .then_with(|| a.path.cmp(&b.path))
        });
        v
    }

    /// Number of records.
    pub fn len(&self) -> usize {
        self.records.len()
    }

    /// True when nothing was run.
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    /// The record of `path`, if it was run.
    pub fn get(&self, path: &str) -> Option<&RunRecord> {
        self.records.get(&path_key(path))
    }

    /// Records that `path` was opened (HIST-006).
    pub fn record_run(&mut self, path: &str, now: u64) {
        let r = self
            .records
            .entry(path_key(path))
            .or_insert_with(|| RunRecord {
                path: path.to_owned(),
                ..RunRecord::default()
            });
        r.count += 1;
        r.last = now;
    }

    /// Sets the run count of `path` (HIST-007, "Set Run Count..."); 0
    /// removes it. A new record gets `now` as its date.
    pub fn set_count(&mut self, path: &str, count: u64, now: u64) {
        if count == 0 {
            self.records.remove(&path_key(path));
            return;
        }
        let r = self
            .records
            .entry(path_key(path))
            .or_insert_with(|| RunRecord {
                path: path.to_owned(),
                count: 0,
                last: now,
            });
        r.count = count;
    }

    /// Drops records not run in `keep_days` (HIST-007); 0 keeps everything.
    pub fn prune(&mut self, now: u64, keep_days: u32) {
        if keep_days == 0 {
            return;
        }
        let oldest = now.saturating_sub(u64::from(keep_days) * DAY);
        self.records.retain(|_, r| r.last >= oldest);
    }

    /// Forgets everything ("Clear Now").
    pub fn clear(&mut self) {
        self.records.clear();
    }
}

impl RunHistory {
    /// The entries of `store` that were run, with their records (for the
    /// Run Count column, `run-count:` and HIST-008). One pass over the
    /// store's names; only names of run files are compared further.
    pub fn entries(
        &self,
        store: &crate::index::store::Store,
    ) -> HashMap<crate::index::store::EntryId, RunRecord> {
        let mut out = HashMap::new();
        if self.records.is_empty() {
            return out;
        }
        // Lower-case name -> keys of the records with that name.
        let mut by_name: HashMap<String, Vec<&String>> = HashMap::new();
        let mut lengths = std::collections::HashSet::new();
        for key in self.records.keys() {
            let name = key.rsplit('\\').next().unwrap_or(key);
            lengths.insert(name.len());
            by_name.entry(name.to_owned()).or_default().push(key);
        }
        for id in store.iter() {
            let name = store.name(id).to_string_lossy();
            if !lengths.contains(&name.len()) && name.is_ascii() {
                continue;
            }
            let Some(keys) = by_name.get(&name.to_lowercase()) else {
                continue;
            };
            let path = path_key(&store.full_path(id));
            if let Some(key) = keys.iter().find(|k| ***k == path) {
                out.insert(id, self.records[*key].clone());
            }
        }
        out
    }
}
