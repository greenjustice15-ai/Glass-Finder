//! The Options dialog (M3.6, PARITY section 6): its pages and settings,
//! with Everything's INI key names, and import and export of the settings.
//!
//! The UI draws the pages from this list (`get_options`), so a setting is
//! described once: its page, label, kind and, when Glass Finder does not
//! act on it yet, the milestone that will. Defaults live in
//! [`crate::settings::DEFAULTS`]; a test keeps the two lists in step.

use crate::settings::{DEFAULTS, Settings};
use serde::Serialize;

/// What a setting holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "type")]
pub enum Kind {
    /// `0` or `1`.
    Bool,
    /// A whole number in a range.
    Number { min: i64, max: i64 },
    /// Free text.
    Text,
    /// One of the listed values (value, label).
    Choice {
        options: &'static [(&'static str, &'static str)],
    },
    /// A keyboard shortcut (`Ctrl+Alt+Space`).
    Hotkey,
    /// A list in Everything's form (`"a,b",c`): `pick` is `folder`, `file`
    /// or `text` (typed only).
    List { pick: &'static str },
}

/// One setting of the dialog.
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OptionDef {
    /// The INI key.
    pub key: &'static str,
    /// The page id.
    pub page: &'static str,
    /// What the dialog shows.
    pub label: &'static str,
    /// What it holds.
    pub kind: Kind,
    /// When Glass Finder does not act on it yet: why, or the milestone that
    /// will (the dialog shows it greyed with this note).
    pub later: Option<&'static str>,
    /// Applied when Glass Finder starts next, not at once.
    pub restart: bool,
}

/// The pages, in the dialog's order (id, title).
pub const PAGES: &[(&str, &str)] = &[
    ("general", "General"),
    ("ui", "UI"),
    ("home", "Home"),
    ("search", "Search"),
    ("results", "Results"),
    ("view", "View"),
    ("context", "Context Menu"),
    ("fonts", "Fonts and Colors"),
    ("keyboard", "Keyboard"),
    ("history", "History"),
    ("indexes", "Indexes"),
    ("volumes", "NTFS, ReFS, FAT, Network"),
    ("folders", "Folders"),
    ("filelists", "File Lists"),
    ("exclude", "Exclude"),
    ("advanced", "Advanced"),
];

const B: Kind = Kind::Bool;
const T: Kind = Kind::Text;
const HOME: Kind = Kind::Choice {
    options: &[("2", "Use last value"), ("1", "On"), ("0", "Off")],
};

const fn o(key: &'static str, page: &'static str, label: &'static str, kind: Kind) -> OptionDef {
    OptionDef {
        key,
        page,
        label,
        kind,
        later: None,
        restart: false,
    }
}

const fn later(
    key: &'static str,
    page: &'static str,
    label: &'static str,
    kind: Kind,
    why: &'static str,
) -> OptionDef {
    OptionDef {
        key,
        page,
        label,
        kind,
        later: Some(why),
        restart: false,
    }
}

const fn restart(
    key: &'static str,
    page: &'static str,
    label: &'static str,
    kind: Kind,
) -> OptionDef {
    OptionDef {
        key,
        page,
        label,
        kind,
        later: None,
        restart: true,
    }
}

/// Every setting of the dialog, by page.
pub const OPTIONS: &[OptionDef] = &[
    // General.
    later(
        "run_on_system_startup",
        "general",
        "Start Glass Finder on system startup",
        B,
        "M3.11 (Windows integration)",
    ),
    later(
        "folder_context_menu",
        "general",
        "Show \"Search Glass Finder...\" in the folder context menu",
        B,
        "M3.11",
    ),
    later(
        "start_menu_shortcuts",
        "general",
        "Start menu shortcuts",
        B,
        "M3.11",
    ),
    later(
        "desktop_shortcut",
        "general",
        "Desktop shortcut",
        B,
        "M3.11",
    ),
    later(
        "url_protocol",
        "general",
        "Glass Finder URL protocol (gf:)",
        B,
        "M3.11",
    ),
    later(
        "efu_association",
        "general",
        "Open .efu file lists with Glass Finder",
        B,
        "M3.11",
    ),
    later(
        "check_for_updates_on_startup",
        "general",
        "Check for updates on startup",
        B,
        "no update server (D-055)",
    ),
    // UI.
    restart(
        "run_in_background",
        "ui",
        "Run in background (closing the window keeps Glass Finder running)",
        B,
    ),
    restart("show_tray_icon", "ui", "Show tray icon", B),
    o(
        "single_click_tray",
        "ui",
        "Single-click the tray icon (off: double-click)",
        B,
    ),
    o(
        "scale",
        "ui",
        "Scale (%)",
        Kind::Number { min: 75, max: 200 },
    ),
    later(
        "open_searches_in_tabs",
        "ui",
        "Open searches in tabs",
        B,
        "tabs (P4)",
    ),
    // Home: what a new search window starts with.
    o("home_match_case", "home", "Match case", HOME),
    o("home_match_whole_word", "home", "Match whole word", HOME),
    o("home_match_path", "home", "Match path", HOME),
    o("home_match_diacritics", "home", "Match diacritics", HOME),
    o("home_match_prefix", "home", "Match prefix", HOME),
    o("home_match_suffix", "home", "Match suffix", HOME),
    o(
        "home_ignore_punctuation",
        "home",
        "Ignore punctuation",
        HOME,
    ),
    o("home_ignore_whitespace", "home", "Ignore white-space", HOME),
    o("home_regex", "home", "Enable regex", HOME),
    o(
        "home_search",
        "home",
        "Search",
        Kind::Choice {
            options: &[("0", "Empty"), ("1", "Use last value")],
        },
    ),
    o(
        "home_sort",
        "home",
        "Sort",
        Kind::Choice {
            options: &[("1", "Use last value"), ("0", "Name")],
        },
    ),
    o(
        "home_columns",
        "home",
        "Columns",
        Kind::Choice {
            options: &[
                ("1", "Use last value"),
                ("0", "Name, Path, Size, Date Modified"),
            ],
        },
    ),
    // Search.
    o("search_as_you_type", "search", "Search as you type", B),
    o(
        "search_delay",
        "search",
        "Search delay (ms)",
        Kind::Number { min: 0, max: 2000 },
    ),
    o(
        "select_search_on_mouse_click",
        "search",
        "Select the search text on mouse click",
        B,
    ),
    o(
        "focus_search_on_activate",
        "search",
        "Focus the search box when the window is activated",
        B,
    ),
    o(
        "match_whole_filename_when_using_wildcards",
        "search",
        "Match the whole file name when using wildcards",
        B,
    ),
    o(
        "allow_literal_operators",
        "search",
        "Allow literal operators (AND, OR, NOT)",
        B,
    ),
    o(
        "convert_forward_slash_to_backslash",
        "search",
        "Replace forward slashes with backslashes",
        B,
    ),
    o(
        "operator_precedence",
        "search",
        "Operator precedence",
        Kind::Choice {
            options: &[
                ("0", "OR before AND (a b|c = a (b|c))"),
                ("1", "AND before OR (a b|c = (a b)|c)"),
            ],
        },
    ),
    // Results.
    o(
        "hide_empty_search_results",
        "results",
        "Hide results when the search is empty",
        B,
    ),
    o(
        "clear_selection_on_search",
        "results",
        "Clear the selection on search",
        B,
    ),
    o(
        "close_on_execute",
        "results",
        "Close the window on execute",
        B,
    ),
    o(
        "double_click_path2",
        "results",
        "Open the path with a double-click in the path column",
        B,
    ),
    o(
        "double_quote_copy_as_path",
        "results",
        "Double quote Copy as Path",
        B,
    ),
    o(
        "rename_select_filepart_only",
        "results",
        "Do not select the extension when renaming",
        B,
    ),
    o(
        "date_descending_first",
        "results",
        "Sort dates descending first",
        B,
    ),
    o(
        "size_descending_first",
        "results",
        "Sort sizes descending first",
        B,
    ),
    later(
        "full_row_select",
        "results",
        "Full row select",
        B,
        "rows are always selected whole (D-055)",
    ),
    o("single_click_open", "results", "Single-click open", B),
    o(
        "open_many_files_warning_threshold",
        "results",
        "Warn before opening more than this many items (0: never)",
        Kind::Number {
            min: 0,
            max: 100_000,
        },
    ),
    o(
        "open_file_command2",
        "results",
        "Open file command ($exec(...) or a command line, %1 = the path)",
        T,
    ),
    o("open_folder_command2", "results", "Open folder command", T),
    o("open_path_command2", "results", "Open path command", T),
    // View.
    o("alternate_row_color", "view", "Alternate row colour", B),
    o(
        "show_mouseover",
        "view",
        "Highlight the row under the mouse",
        B,
    ),
    o(
        "highlight_search_terms",
        "view",
        "Highlight search terms",
        B,
    ),
    o(
        "highlight_filename_only",
        "view",
        "Highlight in the file name only",
        B,
    ),
    o(
        "show_selected_item_in_statusbar",
        "view",
        "Show the selected item in the status bar",
        B,
    ),
    o(
        "show_size_in_statusbar",
        "view",
        "Show the total size in the status bar",
        B,
    ),
    o(
        "include_selected_folder_size_in_statusbar",
        "view",
        "Include folder sizes in the total size",
        B,
    ),
    o(
        "size_standard",
        "view",
        "Size standard",
        Kind::Choice {
            options: &[
                ("0", "JEDEC (1 KB = 1024 bytes)"),
                ("1", "IEC (1 KiB = 1024 bytes)"),
                ("2", "Metric (1 kB = 1000 bytes)"),
            ],
        },
    ),
    o(
        "size_format",
        "view",
        "Size format",
        Kind::Choice {
            options: &[("0", "Auto"), ("1", "Bytes"), ("2", "KB"), ("3", "MB")],
        },
    ),
    // Context menu: Glass Finder's own items (ACT-013).
    o(
        "allow_context_menu",
        "context",
        "Show the Explorer context menu (off: Glass Finder's own menu)",
        B,
    ),
    o("context_menu_open_path", "context", "Open Path", CONTEXT),
    o(
        "context_menu_copy_full_path",
        "context",
        "Copy Full Path",
        CONTEXT,
    ),
    o("context_menu_copy_name", "context", "Copy Name", CONTEXT),
    o(
        "context_menu_set_run_count",
        "context",
        "Set Run Count...",
        CONTEXT,
    ),
    o(
        "context_menu_remove_verbs",
        "context",
        "Remove these shell verbs (separated by ;)",
        T,
    ),
    // Fonts and colours.
    o(
        "theme",
        "fonts",
        "Theme",
        Kind::Choice {
            options: &[("0", "User default"), ("1", "Dark"), ("2", "Light")],
        },
    ),
    o(
        "font_size",
        "fonts",
        "Result list font size (px)",
        Kind::Number { min: 9, max: 32 },
    ),
    o(
        "accent_color",
        "fonts",
        "Accent colour (#rrggbb, empty: the default blue)",
        T,
    ),
    // Keyboard.
    restart(
        "toggle_window_key",
        "keyboard",
        "Toggle window hotkey",
        Kind::Hotkey,
    ),
    restart(
        "show_window_key",
        "keyboard",
        "Show window hotkey",
        Kind::Hotkey,
    ),
    later(
        "new_window_key",
        "keyboard",
        "New window hotkey",
        Kind::Hotkey,
        "one window (D-001)",
    ),
    // History: the History Options of M3.3.
    o(
        "search_history_enabled",
        "history",
        "Enable search history",
        B,
    ),
    o(
        "search_history_keep_forever",
        "history",
        "Keep search history forever",
        B,
    ),
    o(
        "search_history_days_to_keep",
        "history",
        "Days to keep search history",
        Kind::Number {
            min: 1,
            max: 36_500,
        },
    ),
    o(
        "search_history_always_suggest",
        "history",
        "Always suggest from search history",
        B,
    ),
    o("run_history_enabled", "history", "Enable run history", B),
    o(
        "run_history_keep_forever",
        "history",
        "Keep run history forever",
        B,
    ),
    o(
        "run_history_days_to_keep",
        "history",
        "Days to keep run history",
        Kind::Number {
            min: 1,
            max: 36_500,
        },
    ),
    // Indexes, volumes, folders, file lists, exclude (M3.7).
    o("index_size", "indexes", "Index file size", B),
    o("index_date_modified", "indexes", "Index date modified", B),
    o("index_date_created", "indexes", "Index date created", B),
    o("index_date_accessed", "indexes", "Index date accessed", B),
    o("index_attributes", "indexes", "Index attributes", B),
    o("index_recent_changes", "indexes", "Index recent changes", B),
    o("journal", "indexes", "Enable the index journal", B),
    o(
        "journal_max_size",
        "indexes",
        "Index journal size (KB)",
        Kind::Number {
            min: 64,
            max: 1_048_576,
        },
    ),
    o(
        "auto_include_fixed_volumes",
        "volumes",
        "Automatically include new fixed NTFS volumes",
        B,
    ),
    o(
        "auto_include_removable_volumes",
        "volumes",
        "Automatically include new removable NTFS volumes",
        B,
    ),
    o(
        "auto_include_fixed_refs_volumes",
        "volumes",
        "Automatically include new fixed ReFS volumes",
        B,
    ),
    o(
        "auto_include_removable_refs_volumes",
        "volumes",
        "Automatically include new removable ReFS volumes",
        B,
    ),
    o(
        "auto_include_fixed_fat_volumes",
        "volumes",
        "Automatically include new fixed FAT and exFAT volumes",
        B,
    ),
    o(
        "auto_include_removable_fat_volumes",
        "volumes",
        "Automatically include new removable FAT and exFAT volumes",
        B,
    ),
    o(
        "auto_include_remote_volumes",
        "volumes",
        "Automatically include mapped network drives",
        B,
    ),
    o(
        "ntfs_volume_paths",
        "volumes",
        "NTFS drives with their own choice",
        LIST,
    ),
    o(
        "ntfs_volume_includes",
        "volumes",
        "Their choices (1 include, 0 leave out)",
        T,
    ),
    o(
        "refs_volume_paths",
        "volumes",
        "ReFS drives with their own choice",
        LIST,
    ),
    o("refs_volume_includes", "volumes", "Their choices", T),
    o(
        "fat_volume_paths",
        "volumes",
        "FAT drives with their own choice",
        LIST,
    ),
    o("fat_volume_includes", "volumes", "Their choices", T),
    o(
        "folders",
        "folders",
        "Folders",
        Kind::List { pick: "folder" },
    ),
    o(
        "folder_subfolders",
        "folders",
        "Index subfolders (1 or 0 per folder)",
        T,
    ),
    o(
        "folder_monitor_changes",
        "folders",
        "Monitor changes (1 or 0 per folder)",
        T,
    ),
    o(
        "folder_update_types",
        "folders",
        "Rescan (0 never, 1 daily, 2 every interval, per folder)",
        T,
    ),
    o(
        "folder_update_ats",
        "folders",
        "Daily rescan time (HH:MM per folder)",
        T,
    ),
    o(
        "folder_update_intervals",
        "folders",
        "Rescan interval (per folder)",
        T,
    ),
    o(
        "folder_update_interval_types",
        "folders",
        "Interval unit (0 minutes, 1 hours, per folder)",
        T,
    ),
    o(
        "filelist_monitor_changes",
        "filelists",
        "Monitor changes to the file lists",
        B,
    ),
    o(
        "ntfs_volume_monitors",
        "volumes",
        "Monitor changes per drive (1 or 0)",
        T,
    ),
    o(
        "refs_volume_monitors",
        "volumes",
        "Monitor changes per drive",
        T,
    ),
    o(
        "fat_volume_monitors",
        "volumes",
        "Monitor changes per drive",
        T,
    ),
    o(
        "filelists",
        "filelists",
        "File lists",
        Kind::List { pick: "file" },
    ),
    o("exclude_list_enabled", "exclude", "Enable exclude list", B),
    o(
        "exclude_hidden_files_and_folders",
        "exclude",
        "Exclude hidden files and folders",
        B,
    ),
    o(
        "exclude_system_files_and_folders",
        "exclude",
        "Exclude system files and folders",
        B,
    ),
    o(
        "exclude_folders",
        "exclude",
        "Exclude folders (paths, or filters with * ? or regex:)",
        Kind::List { pick: "folder" },
    ),
    o(
        "include_only_folders",
        "exclude",
        "Include only these folders",
        Kind::List { pick: "folder" },
    ),
    o(
        "include_only_files",
        "exclude",
        "Include only files (; list, * ? or regex:)",
        T,
    ),
    o(
        "exclude_files",
        "exclude",
        "Exclude files (; list, * ? or regex:)",
        T,
    ),
];

const LIST: Kind = Kind::List { pick: "text" };

const CONTEXT: Kind = Kind::Choice {
    options: &[("1", "Show"), ("2", "Show with Shift"), ("0", "Hide")],
};

/// The Search page's syntax settings applied to the options of a search
/// (OPTS-004): wildcards matching the whole name, literal operators and the
/// operator precedence.
pub fn syntax(
    mut o: gf_engine::query::SearchOptions,
    s: &Settings,
) -> gf_engine::query::SearchOptions {
    o.match_whole_filename_with_wildcards = s.flag("match_whole_filename_when_using_wildcards");
    o.allow_literal_operators = s.flag("allow_literal_operators");
    o.precedence = if s.get("operator_precedence") == "1" {
        gf_engine::query::Precedence::AndFirst
    } else {
        gf_engine::query::Precedence::OrFirst
    };
    o
}

/// The search text as searched: forward slashes become backslashes with
/// `convert_forward_slash_to_backslash`, except in a regex search.
pub fn typed_text<'a>(
    text: &'a str,
    o: &gf_engine::query::SearchOptions,
    s: &Settings,
) -> std::borrow::Cow<'a, str> {
    if s.flag("convert_forward_slash_to_backslash")
        && !o.regex
        && text.contains('/')
        && !text.contains("regex:")
    {
        std::borrow::Cow::Owned(text.replace('/', "\\"))
    } else {
        std::borrow::Cow::Borrowed(text)
    }
}

/// The dialog's settings with their current values.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OptionsDto {
    pub pages: Vec<(&'static str, &'static str)>,
    pub options: Vec<OptionDef>,
    /// Every key (the Advanced page): key, value, default.
    pub values: Vec<(String, String, String)>,
}

/// The dialog's description and the current values.
pub fn describe(settings: &Settings) -> OptionsDto {
    let values = settings
        .all()
        .into_iter()
        .map(|(k, v)| {
            let d = DEFAULTS
                .iter()
                .find(|(x, _)| *x == k)
                .map_or("", |(_, d)| *d)
                .to_owned();
            (k, v, d)
        })
        .collect();
    OptionsDto {
        pages: PAGES.to_vec(),
        options: OPTIONS.to_vec(),
        values,
    }
}

/// Why `value` is not valid for `key`, if it is not.
pub fn check(key: &str, value: &str) -> Option<String> {
    let def = OPTIONS.iter().find(|o| o.key == key)?;
    match def.kind {
        Kind::Bool if value != "0" && value != "1" => Some(format!("{}: 0 or 1", def.label)),
        Kind::Number { min, max } => match value.trim().parse::<i64>() {
            Ok(n) if (min..=max).contains(&n) => None,
            _ => Some(format!("{}: a number from {min} to {max}", def.label)),
        },
        Kind::Choice { options } if !options.iter().any(|(v, _)| *v == value) => {
            Some(format!("{}: not one of the choices", def.label))
        }
        Kind::Hotkey if !value.is_empty() && !hotkey_ok(value) => {
            Some(format!("{}: not a shortcut", def.label))
        }
        _ => None,
    }
}

fn hotkey_ok(text: &str) -> bool {
    let parts: Vec<&str> = text.split('+').map(str::trim).collect();
    parts.len() >= 2
        && parts.last().is_some_and(|k| !k.is_empty())
        && parts[..parts.len() - 1].iter().all(|m| {
            matches!(
                m.to_ascii_lowercase().as_str(),
                "ctrl" | "alt" | "shift" | "win" | "super"
            )
        })
}

/// The keys the import and export wizard carries: every setting except the
/// window's own state (sort, columns), as Everything leaves out history,
/// filters and bookmarks.
pub fn exported(settings: &Settings) -> String {
    let mut out = String::from("[Glass Finder]\r\n");
    for (k, v) in settings.all() {
        out.push_str(&k);
        out.push('=');
        out.push_str(&v);
        out.push_str("\r\n");
    }
    out
}

/// Applies an exported file to `settings`: known keys with valid values;
/// returns how many were applied and the problems.
pub fn import(settings: &mut Settings, text: &str) -> (usize, Vec<String>) {
    let parsed = Settings::parse(text);
    let mut applied = 0;
    let mut problems = Vec::new();
    for (k, v) in parsed.all() {
        if !DEFAULTS.iter().any(|(d, _)| *d == k) {
            continue;
        }
        if let Some(p) = check(&k, &v) {
            problems.push(p);
            continue;
        }
        if settings.get(&k) != v {
            settings.set(&k, &v);
            applied += 1;
        }
    }
    (applied, problems)
}

/// Sets every setting of `page` back to its default; returns the keys.
pub fn restore_page(settings: &mut Settings, page: &str) -> Vec<&'static str> {
    let keys: Vec<&'static str> = OPTIONS
        .iter()
        .filter(|o| o.page == page)
        .map(|o| o.key)
        .collect();
    for k in &keys {
        if let Some((_, d)) = DEFAULTS.iter().find(|(x, _)| x == k) {
            settings.set(k, d);
        }
    }
    keys
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_option_has_a_valid_default() {
        for o in OPTIONS {
            let d = DEFAULTS
                .iter()
                .find(|(k, _)| *k == o.key)
                .unwrap_or_else(|| panic!("{} has no default", o.key));
            assert_eq!(check(o.key, d.1), None, "{}", o.key);
            assert!(PAGES.iter().any(|(p, _)| *p == o.page), "{}", o.key);
        }
        let keys: std::collections::HashSet<&str> = OPTIONS.iter().map(|o| o.key).collect();
        assert_eq!(keys.len(), OPTIONS.len(), "a key twice");
    }

    #[test]
    fn search_settings_change_the_syntax() {
        let mut s = Settings::in_memory();
        let o = syntax(gf_engine::query::SearchOptions::DEFAULT, &s);
        assert!(o.match_whole_filename_with_wildcards);
        assert_eq!(o.precedence, gf_engine::query::Precedence::OrFirst);
        s.set("operator_precedence", "1");
        s.set("allow_literal_operators", "1");
        s.set("convert_forward_slash_to_backslash", "1");
        let o = syntax(o, &s);
        assert_eq!(o.precedence, gf_engine::query::Precedence::AndFirst);
        assert!(o.allow_literal_operators);
        assert_eq!(typed_text("docs/old", &o, &s), "docs\\old");
        assert_eq!(typed_text("regex:a/b", &o, &s), "regex:a/b");
    }

    #[test]
    fn values_are_checked() {
        assert!(check("search_delay", "5000").is_some());
        assert_eq!(check("search_delay", "100"), None);
        assert!(check("close_on_execute", "yes").is_some());
        assert!(check("theme", "7").is_some());
        assert_eq!(check("toggle_window_key", "Ctrl+Alt+Space"), None);
        assert!(check("toggle_window_key", "Space").is_some());
        assert_eq!(check("unknown_key", "x"), None);
    }

    #[test]
    fn export_import_and_restore() {
        let mut a = Settings::in_memory();
        a.set("close_on_execute", "1");
        a.set("search_delay", "250");
        let text = exported(&a);
        assert!(text.contains("close_on_execute=1\r\n"));
        let mut b = Settings::in_memory();
        let (n, problems) = import(&mut b, &format!("{text}theme=9\r\nnot_a_setting=1\r\n"));
        assert_eq!(n, 2, "{problems:?}");
        assert_eq!(problems.len(), 1);
        assert_eq!(b.get("search_delay"), "250");
        let keys = restore_page(&mut b, "results");
        assert!(keys.contains(&"close_on_execute"));
        assert_eq!(b.get("close_on_execute"), "0");
        assert_eq!(b.get("search_delay"), "250");
        assert!(
            describe(&b)
                .values
                .iter()
                .any(|(k, v, d)| k == "search_delay" && v == "250" && d == "0")
        );
    }
}
