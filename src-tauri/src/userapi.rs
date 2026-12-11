//! What the UI reads and changes of the user's lists (M3.3): filters,
//! macros, bookmarks, search and run history, settings, and the Advanced
//! Search dialog's text. Plain functions over [`Core`] with serde types, so
//! the Tauri commands in `app` stay thin and this is tested everywhere.

use crate::core::{Core, filetime_to_unix_ms};
use gf_engine::lists::{
    Bookmark, Bookmarks, Filter, Filters, HistoryOrder, MatchFlags, UserMacro, UserMacros,
};
use gf_engine::query::advanced::{AdvancedSearch, DateField, SizeCondition};
use serde::{Deserialize, Serialize};

/// Match settings as the UI names them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FlagsDto {
    /// Match case.
    pub match_case: bool,
    /// Match whole words.
    pub match_whole_word: bool,
    /// Match path.
    pub match_path: bool,
    /// Match diacritics.
    pub match_diacritics: bool,
    /// Match prefix.
    pub match_prefix: bool,
    /// Match suffix.
    pub match_suffix: bool,
    /// Ignore punctuation.
    pub ignore_punctuation: bool,
    /// Ignore white space.
    pub ignore_whitespace: bool,
    /// Regex.
    pub regex: bool,
}

impl From<MatchFlags> for FlagsDto {
    fn from(f: MatchFlags) -> Self {
        Self {
            match_case: f.case,
            match_whole_word: f.whole_word,
            match_path: f.path,
            match_diacritics: f.diacritics,
            match_prefix: f.prefix,
            match_suffix: f.suffix,
            ignore_punctuation: f.ignore_punctuation,
            ignore_whitespace: f.ignore_whitespace,
            regex: f.regex,
        }
    }
}

impl From<FlagsDto> for MatchFlags {
    fn from(f: FlagsDto) -> Self {
        Self {
            case: f.match_case,
            whole_word: f.match_whole_word,
            path: f.match_path,
            diacritics: f.match_diacritics,
            prefix: f.match_prefix,
            suffix: f.match_suffix,
            ignore_punctuation: f.ignore_punctuation,
            ignore_whitespace: f.ignore_whitespace,
            regex: f.regex,
        }
    }
}

/// A filter.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FilterDto {
    /// Name.
    pub name: String,
    /// Search text.
    pub search: String,
    /// Match settings.
    pub flags: FlagsDto,
    /// Macro name.
    pub macro_name: String,
    /// Keyboard shortcut (`Ctrl+Shift+1`).
    pub key: String,
}

/// A bookmark.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BookmarkDto {
    /// Name.
    pub name: String,
    /// Menu folder.
    pub folder: String,
    /// Search text.
    pub search: String,
    /// Match settings.
    pub flags: FlagsDto,
    /// Filter name.
    pub filter: String,
    /// Sort column (`name`, `path`, `size`, `dateModified`) or empty.
    pub sort: String,
    /// Sort descending.
    pub descending: bool,
    /// Macro name.
    pub macro_name: String,
    /// Keyboard shortcut.
    pub key: String,
}

/// A user macro.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MacroDto {
    /// Name.
    pub name: String,
    /// Search text with `$param:`.
    pub search: String,
}

/// All lists at once.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListsDto {
    /// Filters.
    pub filters: Vec<FilterDto>,
    /// Bookmarks.
    pub bookmarks: Vec<BookmarkDto>,
    /// User macros.
    pub macros: Vec<MacroDto>,
}

/// One search of the history.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchHistoryDto {
    /// Search text.
    pub search: String,
    /// Times searched.
    pub count: u64,
    /// Last searched, ms since 1970.
    pub date: i64,
}

/// One run record.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunHistoryDto {
    /// Full path.
    pub path: String,
    /// Run count.
    pub count: u64,
    /// Last run, ms since 1970.
    pub date: i64,
}

/// The Advanced Search dialog's fields, as the UI sends them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AdvancedDto {
    /// All of these words.
    pub all_words: String,
    /// Any of these words.
    pub any_words: String,
    /// None of these words.
    pub none_words: String,
    /// Exact phrase.
    pub phrase: String,
    /// Match case.
    pub match_case: bool,
    /// Whole words.
    pub whole_words: bool,
    /// Diacritics.
    pub diacritics: bool,
    /// Regex.
    pub regex: bool,
    /// Folder.
    pub folder: String,
    /// Include subfolders.
    pub subfolders: bool,
    /// Filter name ("" for any).
    pub filter: String,
    /// Custom extensions.
    pub extensions: String,
    /// Content text.
    pub content: String,
    /// Content: match case.
    pub content_case: bool,
    /// Content: whole words.
    pub content_whole_words: bool,
    /// `any`, `is`, `lessThan`, `moreThan`, `between`.
    pub size: String,
    /// Size value.
    pub size_value: String,
    /// Second size value.
    pub size_value2: String,
    /// `modified`, `created`, `accessed`, `run`.
    pub date_field: String,
    /// Date value.
    pub date: String,
    /// Attributes set.
    pub attributes: String,
    /// Attributes not set.
    pub not_attributes: String,
}

/// The lists.
pub fn lists(core: &Core) -> ListsDto {
    let u = core.user();
    ListsDto {
        filters: u
            .filters
            .0
            .iter()
            .map(|f| FilterDto {
                name: f.name.clone(),
                search: f.search.clone(),
                flags: f.flags.into(),
                macro_name: f.macro_name.clone(),
                key: f.key.clone(),
            })
            .collect(),
        bookmarks: u
            .bookmarks
            .0
            .iter()
            .map(|b| BookmarkDto {
                name: b.name.clone(),
                folder: b.folder.clone(),
                search: b.search.clone(),
                flags: b.flags.into(),
                filter: b.filter.clone(),
                sort: sort_to_ui(&b.sort),
                descending: b.descending,
                macro_name: b.macro_name.clone(),
                key: b.key.clone(),
            })
            .collect(),
        macros: u
            .macros
            .0
            .iter()
            .map(|m| MacroDto {
                name: m.name.clone(),
                search: m.search.clone(),
            })
            .collect(),
    }
}

/// Everything's sort names in `Bookmarks.csv` and the UI's keys.
const SORTS: [(&str, &str); 4] = [
    ("Name", "name"),
    ("Path", "path"),
    ("Size", "size"),
    ("Date Modified", "dateModified"),
];

fn sort_to_ui(s: &str) -> String {
    SORTS
        .iter()
        .find(|(e, _)| e.eq_ignore_ascii_case(s.trim()))
        .map_or(String::new(), |(_, u)| (*u).to_owned())
}

fn sort_from_ui(s: &str) -> String {
    SORTS
        .iter()
        .find(|(_, u)| *u == s)
        .map_or(String::new(), |(e, _)| (*e).to_owned())
}

/// Replaces the filters (Organize Filters, FLT-005). An empty list restores
/// the defaults.
pub fn set_filters(core: &Core, filters: Vec<FilterDto>) {
    let list = if filters.is_empty() {
        Filters::defaults()
    } else {
        Filters(
            filters
                .into_iter()
                .map(|f| Filter {
                    name: f.name,
                    search: f.search,
                    flags: f.flags.into(),
                    macro_name: f.macro_name,
                    key: f.key,
                })
                .collect(),
        )
    };
    core.user().set_filters(list);
}

/// Replaces the bookmarks (Organize Bookmarks, BM-002). Columns Glass
/// Finder does not use are kept for bookmarks that keep their name.
pub fn set_bookmarks(core: &Core, bookmarks: Vec<BookmarkDto>) {
    let mut u = core.user();
    let old = u.bookmarks.clone();
    let list = Bookmarks(
        bookmarks
            .into_iter()
            .map(|b| Bookmark {
                extra: old
                    .find(&b.name)
                    .map(|o| o.extra.clone())
                    .unwrap_or_default(),
                sort: sort_from_ui(&b.sort),
                name: b.name,
                folder: b.folder,
                search: b.search,
                flags: b.flags.into(),
                filter: b.filter,
                descending: b.descending,
                macro_name: b.macro_name,
                key: b.key,
            })
            .collect(),
    );
    u.set_bookmarks(list);
}

/// Replaces the user macros.
pub fn set_macros(core: &Core, macros: Vec<MacroDto>) {
    core.user().set_macros(UserMacros(
        macros
            .into_iter()
            .map(|m| UserMacro {
                name: m.name,
                search: m.search,
            })
            .collect(),
    ));
}

/// Suggestions from the search history for the typed text (HIST-003).
pub fn suggestions(core: &Core, typed: &str) -> Vec<String> {
    let u = core.user();
    let max = usize::try_from(u.settings.number("search_history_suggestion_max")).unwrap_or(8);
    u.search_history.suggestions(typed, max.max(1))
}

/// The search history in an order: `search`, `count` or `date` (HIST-004).
pub fn search_history(core: &Core, order: &str) -> Vec<SearchHistoryDto> {
    let order = match order {
        "search" => HistoryOrder::Search,
        "count" => HistoryOrder::Count,
        _ => HistoryOrder::Date,
    };
    core.user()
        .search_history
        .sorted(order)
        .into_iter()
        .map(|r| SearchHistoryDto {
            search: r.search,
            count: r.count,
            date: filetime_to_unix_ms(r.last),
        })
        .collect()
}

/// The run history, most run first.
pub fn run_history(core: &Core) -> Vec<RunHistoryDto> {
    core.user()
        .run_history
        .list()
        .into_iter()
        .map(|r| RunHistoryDto {
            path: r.path,
            count: r.count,
            date: filetime_to_unix_ms(r.last),
        })
        .collect()
}

/// Every setting with its value.
pub fn settings(core: &Core) -> Vec<(String, String)> {
    core.user().settings.all()
}

/// Sets settings and saves them.
pub fn set_settings(core: &Core, values: Vec<(String, String)>) {
    let mut u = core.user();
    for (k, v) in values {
        u.settings.set(&k, &v);
    }
    u.save_settings();
}

/// The Advanced Search dialog's search text (ADV-009). The filter becomes
/// its macro when it has one, otherwise its search in a group.
pub fn advanced_text(core: &Core, a: AdvancedDto) -> String {
    let file_type = core
        .user()
        .filters
        .find(&a.filter)
        .filter(|f| !f.is_everything())
        .map(|f| {
            if f.macro_name.trim().is_empty() {
                format!("<{}>", f.macro_text())
            } else {
                format!("{}:", f.macro_name.trim())
            }
        })
        .unwrap_or_default();
    AdvancedSearch {
        all_words: a.all_words,
        any_words: a.any_words,
        none_words: a.none_words,
        phrase: a.phrase,
        match_case: a.match_case,
        whole_words: a.whole_words,
        diacritics: a.diacritics,
        regex: a.regex,
        folder: a.folder,
        subfolders: a.subfolders,
        file_type,
        extensions: a.extensions,
        content: a.content,
        content_case: a.content_case,
        content_whole_words: a.content_whole_words,
        size: match a.size.as_str() {
            "is" => SizeCondition::Is,
            "lessThan" => SizeCondition::LessThan,
            "moreThan" => SizeCondition::MoreThan,
            "between" => SizeCondition::Between,
            _ => SizeCondition::Any,
        },
        size_value: a.size_value,
        size_value2: a.size_value2,
        date_field: match a.date_field.as_str() {
            "created" => DateField::Created,
            "accessed" => DateField::Accessed,
            "run" => DateField::Run,
            _ => DateField::Modified,
        },
        date: a.date,
        attributes: a.attributes,
        not_attributes: a.not_attributes,
    }
    .text()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::SearchRequest;
    use gf_engine::index::store::{Kind, Meta, Name, Store};

    fn core() -> Core {
        let mut s = Store::default();
        let c = s
            .insert_root(Name::new("C:").unwrap(), &Meta::UNKNOWN)
            .unwrap();
        for n in ["song.mp3", "song.txt", "report.pdf", "Song.flac"] {
            s.insert(c, Name::new(n).unwrap(), Kind::File, &Meta::UNKNOWN)
                .unwrap();
        }
        let core = Core::new();
        core.install(s, false);
        core
    }

    fn names(core: &Core, req: &SearchRequest) -> Vec<String> {
        let r = core.search(req);
        let rows = core.rows(r.view_id, 0, 100).rows;
        rows.into_iter().map(|r| r.name).collect()
    }

    #[test]
    fn filters_macros_and_regex_in_searches() {
        let core = core();
        let req = |text: &str, filter: &str| SearchRequest {
            text: text.into(),
            filter: filter.into(),
            ..SearchRequest::default()
        };
        assert_eq!(
            names(&core, &req("song", "Audio")),
            ["Song.flac", "song.mp3"]
        );
        assert_eq!(names(&core, &req("", "Audio")), ["Song.flac", "song.mp3"]);
        assert_eq!(names(&core, &req("song", "Everything")).len(), 3);
        assert_eq!(names(&core, &req("song", "no such filter")).len(), 3);
        // The filter's own match case applies to its text only.
        let mut filters = lists(&core).filters;
        filters.push(FilterDto {
            name: "Upper".into(),
            search: "Song".into(),
            flags: FlagsDto {
                match_case: true,
                ..FlagsDto::default()
            },
            macro_name: "up".into(),
            ..FilterDto::default()
        });
        set_filters(&core, filters);
        assert_eq!(names(&core, &req("", "Upper")), ["Song.flac"]);
        assert_eq!(names(&core, &req("up:", "")), ["Song.flac"]);
        set_macros(
            &core,
            vec![MacroDto {
                name: "kind".into(),
                search: "ext:$param:".into(),
            }],
        );
        assert_eq!(names(&core, &req("kind:txt", "")), ["song.txt"]);
        let regex = SearchRequest {
            text: "^song\\.(txt|mp3)$".into(),
            regex: true,
            ..SearchRequest::default()
        };
        assert_eq!(names(&core, &regex), ["song.mp3", "song.txt"]);
        // The filter's terms are not highlighted, the search's are.
        let r = core.search(&req("rep", "Document"));
        let row = &core.rows(r.view_id, 0, 1).rows[0];
        assert_eq!(row.name_highlights, [[0, 3]]);
        // An empty filter list restores the defaults.
        set_filters(&core, Vec::new());
        assert_eq!(lists(&core).filters.len(), 8);
    }

    #[test]
    fn run_history_marks_rows_and_picks_the_top_one() {
        let core = core();
        let r = core.search(&SearchRequest {
            text: "song".into(),
            ..SearchRequest::default()
        });
        assert_eq!(core.top_run_row(r.view_id), None);
        // Rows: Song.flac, song.mp3, song.txt.
        core.record_run(r.view_id, 1).unwrap();
        core.record_run(r.view_id, 2).unwrap();
        core.record_run(r.view_id, 2).unwrap();
        assert_eq!(core.top_run_row(r.view_id), Some(2));
        let rows = core.rows(r.view_id, 0, 3).rows;
        assert_eq!(rows[0].run_count, None);
        assert_eq!(rows[1].run_count, Some(1));
        assert_eq!(rows[2].run_count, Some(2));
        core.set_run_count(r.view_id, 0, 9).unwrap();
        assert_eq!(core.top_run_row(r.view_id), Some(0));
        assert_eq!(run_history(&core)[0].count, 9);
        assert_eq!(run_history(&core)[0].path, "C:\\Song.flac");
    }

    #[test]
    fn search_history_needs_the_setting() {
        let core = core();
        core.record_search("song");
        assert!(search_history(&core, "date").is_empty());
        set_settings(&core, vec![("search_history_enabled".into(), "1".into())]);
        core.record_search("song");
        core.record_search("son");
        core.record_search("song");
        assert_eq!(suggestions(&core, "so"), ["song", "son"]);
        let h = search_history(&core, "count");
        assert_eq!((h[0].search.as_str(), h[0].count), ("song", 2));
        assert!(settings(&core).contains(&("search_history_enabled".into(), "1".into())));
    }

    #[test]
    fn bookmarks_keep_unknown_columns_and_sort_names() {
        let core = core();
        core.user().set_bookmarks(Bookmarks(vec![Bookmark {
            name: "B".into(),
            sort: "Date Modified".into(),
            extra: vec![("View".into(), "1".into())],
            ..Bookmark::default()
        }]));
        let mut b = lists(&core).bookmarks;
        assert_eq!(b[0].sort, "dateModified");
        b[0].search = "x".into();
        b[0].macro_name = "bm".into();
        set_bookmarks(&core, b);
        let u = core.user();
        assert_eq!(
            u.bookmarks.0[0].extra,
            [("View".to_owned(), "1".to_owned())]
        );
        assert_eq!(u.bookmarks.0[0].sort, "Date Modified");
        assert_eq!(u.macro_table().get("bm"), Some("x"));
    }

    #[test]
    fn advanced_text_uses_the_filter_macro() {
        let core = core();
        let a = AdvancedDto {
            all_words: "song".into(),
            filter: "Audio".into(),
            size: "moreThan".into(),
            size_value: "1mb".into(),
            ..AdvancedDto::default()
        };
        assert_eq!(advanced_text(&core, a), "song audio: size:>1mb");
        let f = AdvancedDto {
            filter: "Folder".into(),
            ..AdvancedDto::default()
        };
        assert_eq!(advanced_text(&core, f), "<folder:>");
    }
}
