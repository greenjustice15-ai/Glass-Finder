//! Settings in an INI file with Everything's key names (ARCHITECTURE 10,
//! deviation X-7): `%APPDATA%\GlassFinder\GlassFinder.ini`, one
//! `[Glass Finder]` section of `key=value` lines.
//!
//! Keys that are not set read as their default ([`DEFAULTS`]); only keys
//! that differ from the default are written, plus every key the file already
//! had, so a file edited by hand keeps its lines. Unknown keys are kept
//! as they are. M3.3 uses the history and highlighting keys; the Options
//! dialog (M3.6) adds the rest.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The section name.
pub const SECTION: &str = "Glass Finder";

/// Keys with their defaults (Everything's names; D-052 for the values
/// Everything's documentation does not give).
pub const DEFAULTS: &[(&str, &str)] = &[
    ("search_history_enabled", "0"),
    ("search_history_keep_forever", "1"),
    ("search_history_days_to_keep", "90"),
    ("search_history_always_suggest", "0"),
    ("search_history_suggestion_max", "8"),
    ("search_history_show_all_sort", "2"),
    ("run_history_enabled", "1"),
    ("run_history_keep_forever", "1"),
    ("run_history_days_to_keep", "90"),
    ("highlight_search_terms", "1"),
    ("highlight_filename_only", "0"),
    // Results view (M3.4).
    ("columns", "name:280,path:400,size:96,date-modified:148"),
    ("sort", "name"),
    ("sort_ascending", "1"),
    ("secondary_sort", ""),
    ("secondary_sort_ascending", "1"),
    ("tertiary_sort", ""),
    ("tertiary_sort_ascending", "1"),
    ("sort_mix", "0"),
    ("size_descending_first", "1"),
    ("date_descending_first", "1"),
    ("size_format", "2"),
    ("size_standard", "0"),
    ("clear_selection_on_search", "1"),
    ("show_size_in_statusbar", "1"),
    ("include_selected_folder_size_in_statusbar", "0"),
    ("keyboard_shortcuts", ""),
    // File actions (M3.5).
    ("close_on_execute", "0"),
    ("double_quote_copy_as_path", "0"),
    ("rename_select_filepart_only", "1"),
    ("open_many_files_warning_threshold", "32"),
    ("allow_context_menu", "1"),
    ("open_file_command2", ""),
    ("open_folder_command2", ""),
    ("open_path_command2", ""),
    // Options (M3.6; D-055 for the values Everything's documentation does
    // not give).
    ("run_on_system_startup", "0"),
    ("folder_context_menu", "0"),
    ("start_menu_shortcuts", "0"),
    ("desktop_shortcut", "0"),
    ("url_protocol", "0"),
    ("efu_association", "0"),
    ("check_for_updates_on_startup", "0"),
    ("run_in_background", "1"),
    ("show_tray_icon", "1"),
    ("single_click_tray", "1"),
    ("scale", "100"),
    ("open_searches_in_tabs", "0"),
    ("home_match_case", "2"),
    ("home_match_whole_word", "2"),
    ("home_match_path", "2"),
    ("home_match_diacritics", "2"),
    ("home_match_prefix", "2"),
    ("home_match_suffix", "2"),
    ("home_ignore_punctuation", "2"),
    ("home_ignore_whitespace", "2"),
    ("home_regex", "2"),
    ("home_search", "0"),
    ("home_sort", "1"),
    ("home_columns", "1"),
    ("search_as_you_type", "1"),
    ("search_delay", "0"),
    ("select_search_on_mouse_click", "1"),
    ("focus_search_on_activate", "0"),
    ("match_whole_filename_when_using_wildcards", "1"),
    ("allow_literal_operators", "0"),
    ("convert_forward_slash_to_backslash", "0"),
    ("operator_precedence", "0"),
    ("hide_empty_search_results", "0"),
    ("double_click_path2", "1"),
    ("full_row_select", "1"),
    ("single_click_open", "0"),
    ("alternate_row_color", "0"),
    ("show_mouseover", "1"),
    ("show_selected_item_in_statusbar", "0"),
    ("context_menu_open_path", "1"),
    ("context_menu_copy_full_path", "1"),
    ("context_menu_copy_name", "1"),
    ("context_menu_set_run_count", "1"),
    ("context_menu_remove_verbs", ""),
    ("theme", "0"),
    ("font_size", "13"),
    ("accent_color", ""),
    ("toggle_window_key", "Ctrl+Alt+Space"),
    ("show_window_key", ""),
    ("new_window_key", ""),
    // Indexing (M3.7, D-056).
    ("auto_include_fixed_volumes", "1"),
    ("auto_include_removable_volumes", "0"),
    ("auto_include_fixed_refs_volumes", "0"),
    ("auto_include_removable_refs_volumes", "0"),
    ("auto_include_fixed_fat_volumes", "0"),
    ("auto_include_removable_fat_volumes", "0"),
    ("auto_include_remote_volumes", "0"),
    ("ntfs_volume_paths", ""),
    ("ntfs_volume_includes", ""),
    ("refs_volume_paths", ""),
    ("refs_volume_includes", ""),
    ("fat_volume_paths", ""),
    ("fat_volume_includes", ""),
    ("folders", ""),
    ("folder_subfolders", ""),
    ("folder_monitor_changes", ""),
    ("folder_update_types", ""),
    ("folder_update_ats", ""),
    ("folder_update_intervals", ""),
    ("folder_update_interval_types", ""),
    ("ntfs_volume_monitors", ""),
    ("refs_volume_monitors", ""),
    ("fat_volume_monitors", ""),
    ("filelists", ""),
    ("filelist_monitor_changes", "1"),
    ("exclude_list_enabled", "1"),
    ("exclude_hidden_files_and_folders", "0"),
    ("exclude_system_files_and_folders", "0"),
    ("exclude_folders", ""),
    ("include_only_folders", ""),
    ("include_only_files", ""),
    ("exclude_files", ""),
    ("index_size", "1"),
    ("index_date_modified", "1"),
    ("index_date_created", "0"),
    ("index_date_accessed", "0"),
    ("index_attributes", "0"),
    // M3.7d: recent changes, the index journal and pausing (D-059).
    ("index_recent_changes", "1"),
    ("journal", "1"),
    ("journal_max_size", "1024"),
    ("monitor_pause", "0"),
];

/// An INI file's values.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    values: BTreeMap<String, String>,
    path: Option<PathBuf>,
}

impl Settings {
    /// Settings kept in memory only.
    pub fn in_memory() -> Self {
        Self::default()
    }

    /// Reads `path`; a missing or unreadable file gives the defaults.
    pub fn load(path: PathBuf) -> Self {
        let text = std::fs::read(&path)
            .map(|b| String::from_utf8_lossy(&b).into_owned())
            .unwrap_or_default();
        let mut s = Self::parse(&text);
        s.path = Some(path);
        s
    }

    /// Reads INI text: `key=value` lines of the `[Glass Finder]` section (or
    /// of no section). `;` and `#` start comments; keys ignore case.
    pub fn parse(text: &str) -> Self {
        let mut values = BTreeMap::new();
        let mut in_section = true;
        for line in text.lines() {
            let line = line.trim().trim_start_matches('\u{feff}');
            if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
                continue;
            }
            if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                in_section = name.trim().eq_ignore_ascii_case(SECTION);
                continue;
            }
            if !in_section {
                continue;
            }
            if let Some((k, v)) = line.split_once('=') {
                values.insert(k.trim().to_ascii_lowercase(), v.trim().to_owned());
            }
        }
        Self { values, path: None }
    }

    /// The file's text: the section header and every key set, sorted.
    pub fn to_text(&self) -> String {
        let mut out = format!("[{SECTION}]\r\n");
        for (k, v) in &self.values {
            out.push_str(k);
            out.push('=');
            out.push_str(v);
            out.push_str("\r\n");
        }
        out
    }

    /// Writes the file (through a temporary file and a rename). No-op for
    /// settings in memory.
    pub fn save(&self) -> std::io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        write_atomic(path, self.to_text().as_bytes())
    }

    /// The value of `key`, or its default, or empty.
    pub fn get(&self, key: &str) -> String {
        let key = key.to_ascii_lowercase();
        self.values
            .get(&key)
            .cloned()
            .or_else(|| default_of(&key).map(str::to_owned))
            .unwrap_or_default()
    }

    /// `key` as a flag (non-zero is on).
    pub fn flag(&self, key: &str) -> bool {
        self.get(key).trim().parse::<i64>().is_ok_and(|n| n != 0)
    }

    /// `key` as a number (0 when unreadable).
    pub fn number(&self, key: &str) -> u64 {
        self.get(key).trim().parse().unwrap_or(0)
    }

    /// Sets `key`. A value equal to the default removes the line unless the
    /// file had it.
    pub fn set(&mut self, key: &str, value: &str) {
        let key = key.to_ascii_lowercase();
        if default_of(&key) == Some(value) && !self.values.contains_key(&key) {
            return;
        }
        self.values.insert(key, value.to_owned());
    }

    /// Every key with its current value: the defaults, then keys the file
    /// has that have no default.
    pub fn all(&self) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = DEFAULTS
            .iter()
            .map(|(k, _)| ((*k).to_owned(), self.get(k)))
            .collect();
        for (k, v) in &self.values {
            if default_of(k).is_none() {
                out.push((k.clone(), v.clone()));
            }
        }
        out
    }

    /// The days a history keeps entries: 0 for forever.
    pub fn keep_days(&self, prefix: &str) -> u32 {
        if self.flag(&format!("{prefix}_keep_forever")) {
            0
        } else {
            u32::try_from(self.number(&format!("{prefix}_days_to_keep"))).unwrap_or(u32::MAX)
        }
    }
}

fn default_of(key: &str) -> Option<&'static str> {
    DEFAULTS.iter().find(|(k, _)| *k == key).map(|(_, v)| *v)
}

/// Writes `bytes` to `path` through `path.tmp` and a rename, creating the
/// folder.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_parse_and_write() {
        let mut s = Settings::parse(
            "; comment\r\n[Glass Finder]\r\nSearch_History_Enabled = 1\r\nunknown_key=x\r\n[Other]\r\nrun_history_enabled=0\r\n",
        );
        assert!(s.flag("search_history_enabled"));
        assert!(s.flag("run_history_enabled"));
        assert_eq!(s.get("unknown_key"), "x");
        assert_eq!(s.number("search_history_days_to_keep"), 90);
        assert_eq!(s.keep_days("search_history"), 0);
        s.set("search_history_keep_forever", "0");
        s.set("search_history_days_to_keep", "30");
        assert_eq!(s.keep_days("search_history"), 30);
        s.set("highlight_filename_only", "0");
        assert_eq!(
            s.to_text(),
            "[Glass Finder]\r\nsearch_history_days_to_keep=30\r\nsearch_history_enabled=1\r\nsearch_history_keep_forever=0\r\nunknown_key=x\r\n"
        );
        assert_eq!(Settings::parse(&s.to_text()).values, s.values);
        assert!(s.all().iter().any(|(k, v)| k == "unknown_key" && v == "x"));
    }

    #[test]
    fn load_and_save_through_a_file() {
        let dir = std::env::temp_dir().join(format!("gf-settings-{}", std::process::id()));
        let path = dir.join("GlassFinder.ini");
        let mut s = Settings::load(path.clone());
        assert!(!s.flag("search_history_enabled"));
        s.set("search_history_enabled", "1");
        s.save().unwrap();
        assert!(Settings::load(path).flag("search_history_enabled"));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
