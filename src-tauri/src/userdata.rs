//! The user's lists and settings on disk (ARCHITECTURE 10): filters,
//! macros, bookmarks, search and run history as Everything-compatible CSV
//! files, and the settings INI, all in `%APPDATA%\GlassFinder` (M3.3).
//!
//! Each list is saved when it changes (histories at most once per change
//! batch the caller decides). A file that cannot be read gives the default
//! list (filters: Everything's defaults); a file that cannot be written is
//! reported on stderr and the list stays in memory.

use crate::settings::{Settings, write_atomic};
use gf_engine::index::store::{EntryId, Store};
use gf_engine::lists::{
    Bookmarks, Filters, RunHistory, RunRecord, SearchHistory, UserMacros, macro_table,
};
use gf_engine::query::macros::Macros;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// File names in the data folder.
pub const FILTERS: &str = "Filters.csv";
/// User macros.
pub const MACROS: &str = "Macros.csv";
/// Bookmarks.
pub const BOOKMARKS: &str = "Bookmarks.csv";
/// Search history.
pub const SEARCH_HISTORY: &str = "Search History.csv";
/// Run history.
pub const RUN_HISTORY: &str = "Run History.csv";
/// Settings.
pub const SETTINGS: &str = "GlassFinder.ini";

/// The lists and settings of one instance.
#[derive(Debug)]
pub struct UserData {
    dir: Option<PathBuf>,
    /// Settings (INI).
    pub settings: Settings,
    /// Filters, in menu order.
    pub filters: Filters,
    /// User macros.
    pub macros: UserMacros,
    /// Bookmarks.
    pub bookmarks: Bookmarks,
    /// Search history.
    pub search_history: SearchHistory,
    /// Run history.
    pub run_history: RunHistory,
    table: Macros,
    /// Run records by entry, for a store generation.
    run_entries: Option<(u64, Arc<HashMap<EntryId, RunRecord>>)>,
}

impl Default for UserData {
    fn default() -> Self {
        let mut d = Self {
            dir: None,
            settings: Settings::in_memory(),
            filters: Filters::defaults(),
            macros: UserMacros::default(),
            bookmarks: Bookmarks::default(),
            search_history: SearchHistory::default(),
            run_history: RunHistory::default(),
            table: Macros::new(),
            run_entries: None,
        };
        d.rebuild_macros();
        d
    }
}

fn read(dir: &Path, name: &str) -> Option<Vec<u8>> {
    std::fs::read(dir.join(name)).ok()
}

impl UserData {
    /// Loads everything from `dir` (missing files give the defaults).
    pub fn load(dir: PathBuf) -> Self {
        let mut d = Self {
            settings: Settings::load(dir.join(SETTINGS)),
            filters: read(&dir, FILTERS).map_or_else(Filters::defaults, |b| Filters::read(&b)),
            macros: read(&dir, MACROS)
                .map(|b| UserMacros::read(&b))
                .unwrap_or_default(),
            bookmarks: read(&dir, BOOKMARKS)
                .map(|b| Bookmarks::read(&b))
                .unwrap_or_default(),
            search_history: read(&dir, SEARCH_HISTORY)
                .map(|b| SearchHistory::read(&b))
                .unwrap_or_default(),
            run_history: read(&dir, RUN_HISTORY)
                .map(|b| RunHistory::read(&b))
                .unwrap_or_default(),
            dir: Some(dir),
            ..Self::default()
        };
        d.rebuild_macros();
        d
    }

    /// The data folder, if the lists are saved.
    pub fn dir(&self) -> Option<&Path> {
        self.dir.as_deref()
    }

    /// The macro table of the lists.
    pub fn macro_table(&self) -> &Macros {
        &self.table
    }

    fn rebuild_macros(&mut self) {
        self.table = macro_table(&self.macros, &self.filters, &self.bookmarks);
    }

    fn write(&self, name: &str, bytes: &[u8]) {
        if let Some(dir) = &self.dir
            && let Err(e) = write_atomic(&dir.join(name), bytes)
        {
            eprintln!("Glass Finder: saving {name} failed: {e}");
        }
    }

    /// Replaces the filters and saves them.
    pub fn set_filters(&mut self, filters: Filters) {
        self.filters = filters;
        self.rebuild_macros();
        self.write(FILTERS, &self.filters.write());
    }

    /// Replaces the user macros and saves them.
    pub fn set_macros(&mut self, macros: UserMacros) {
        self.macros = macros;
        self.rebuild_macros();
        self.write(MACROS, &self.macros.write());
    }

    /// Replaces the bookmarks and saves them.
    pub fn set_bookmarks(&mut self, bookmarks: Bookmarks) {
        self.bookmarks = bookmarks;
        self.rebuild_macros();
        self.write(BOOKMARKS, &self.bookmarks.write());
    }

    /// Saves the settings.
    pub fn save_settings(&self) {
        if let Err(e) = self.settings.save() {
            eprintln!("Glass Finder: saving the settings failed: {e}");
        }
    }

    /// Records a search in the search history when it is enabled (HIST-001)
    /// and saves it.
    pub fn record_search(&mut self, text: &str, now: u64) {
        if !self.settings.flag("search_history_enabled") {
            return;
        }
        self.search_history.record(text, now);
        self.search_history
            .prune(now, self.settings.keep_days("search_history"));
        self.write(SEARCH_HISTORY, &self.search_history.write());
    }

    /// Clears the search history ("Clear Now", HIST-002).
    pub fn clear_search_history(&mut self) {
        self.search_history = SearchHistory::default();
        self.write(SEARCH_HISTORY, &self.search_history.write());
    }

    /// Records that `path` was opened when the run history is enabled
    /// (HIST-006) and saves it.
    pub fn record_run(&mut self, path: &str, now: u64) {
        if !self.settings.flag("run_history_enabled") {
            return;
        }
        self.run_history.record_run(path, now);
        self.run_history
            .prune(now, self.settings.keep_days("run_history"));
        self.run_changed();
    }

    /// Sets the run count of `path` (HIST-007) and saves the run history.
    pub fn set_run_count(&mut self, path: &str, count: u64, now: u64) {
        self.run_history.set_count(path, count, now);
        self.run_changed();
    }

    /// Clears the run history ("Clear Now", HIST-007).
    pub fn clear_run_history(&mut self) {
        self.run_history.clear();
        self.run_changed();
    }

    fn run_changed(&mut self) {
        self.run_entries = None;
        self.write(RUN_HISTORY, &self.run_history.write());
    }

    /// The run records of the entries of `store` (cached per store
    /// generation and run history change).
    pub fn run_entries(&mut self, store: &Store) -> Arc<HashMap<EntryId, RunRecord>> {
        let generation = store.generation();
        if self
            .run_entries
            .as_ref()
            .is_none_or(|(g, _)| *g != generation)
        {
            self.run_entries = Some((generation, Arc::new(self.run_history.entries(store))));
        }
        self.run_entries.as_ref().expect("just set").1.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gf_engine::lists::Filter;

    #[test]
    fn lists_are_saved_and_loaded_again() {
        let dir = std::env::temp_dir().join(format!("gf-userdata-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut d = UserData::load(dir.clone());
        assert_eq!(d.filters, Filters::defaults());
        assert!(d.macro_table().get("audio").is_some());
        let mut f = d.filters.clone();
        f.0.push(Filter {
            name: "Mine".into(),
            search: "x".into(),
            macro_name: "mine".into(),
            ..Filter::default()
        });
        d.set_filters(f.clone());
        assert_eq!(d.macro_table().get("mine"), Some("x"));
        d.record_search("off by default", 1);
        d.settings.set("search_history_enabled", "1");
        d.save_settings();
        d.record_search("report", 2);
        d.record_run("C:\\a.txt", 3);
        d.set_run_count("C:\\b.txt", 7, 4);

        let back = UserData::load(dir.clone());
        assert_eq!(back.filters, f);
        assert_eq!(back.search_history.0.len(), 1);
        assert_eq!(back.search_history.0[0].search, "report");
        assert_eq!(back.run_history.get("c:\\a.txt").unwrap().count, 1);
        assert_eq!(back.run_history.get("c:\\b.txt").unwrap().count, 7);
        assert!(back.settings.flag("search_history_enabled"));
        assert!(dir.join("Search History.csv").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
