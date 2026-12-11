use super::*;
use crate::index::store::{Kind, Meta, Name, Store};
use crate::query::{CancelToken, Query, SearchOptions};

#[test]
fn table_reads_quotes_bom_and_blank_lines() {
    let data = b"\xEF\xBB\xBFName,Search\r\n\r\n\"a, b\",\"say \"\"hi\"\"\"\r\nc,d\n";
    let t = Table::read(data);
    assert_eq!(t.header, ["Name", "Search"]);
    assert_eq!(
        t.rows,
        [
            vec!["a, b".to_owned(), "say \"hi\"".into()],
            vec!["c".into(), "d".into()]
        ]
    );
    assert_eq!(t.column(&["search"]), Some(1));
    assert_eq!(t.column(&["Search Text", "SEARCH"]), Some(1));
    assert_eq!(t.column(&["x"]), None);
}

#[test]
fn table_writes_crlf_and_quotes_text_columns() {
    let t = Table {
        header: vec!["Name".into(), "N".into()],
        rows: vec![
            vec!["a\"b".into(), "1".into()],
            vec!["x".into(), "2,3".into()],
        ],
    };
    assert_eq!(
        String::from_utf8(t.write(&[0])).unwrap(),
        "Name,N\r\n\"a\"\"b\",1\r\n\"x\",\"2,3\"\r\n"
    );
    assert_eq!(Table::read(&t.write(&[0])), t);
}

#[test]
fn default_filters_are_everythings() {
    let f = Filters::defaults();
    let names: Vec<&str> = f.0.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "Everything",
            "Audio",
            "Compressed",
            "Document",
            "Executable",
            "Folder",
            "Image",
            "Video"
        ]
    );
    assert!(f.0[0].is_everything());
    assert!(
        f.find("audio")
            .unwrap()
            .search
            .starts_with("ext:aac;ac3;adt;")
    );
    assert_eq!(f.find("Audio").unwrap().macro_name, "audio");
    assert_eq!(f.find("Compressed").unwrap().macro_name, "zip");
    assert_eq!(f.find("folder").unwrap().search, "folder:");
}

#[test]
fn filters_round_trip_and_read_everything_14() {
    let mut f = Filters::defaults();
    f.0.push(Filter {
        name: "Mine, \"quoted\"".into(),
        search: "report <a|b>".into(),
        flags: MatchFlags {
            case: true,
            path: true,
            ignore_whitespace: true,
            ..MatchFlags::default()
        },
        macro_name: "mine".into(),
        key: "Ctrl+Shift+M".into(),
    });
    let bytes = f.write();
    assert!(bytes.starts_with(
        b"Name,Case,Whole Word,Path,Diacritics,Prefix,Suffix,Ignore Punctuation,Ignore Whitespace,Regex,Search,Macro,Key\r\n\"Everything\",0,0,0,0,0,0,0,0,0,\"\",\"\",\"\"\r\n"
    ));
    assert_eq!(Filters::read(&bytes), f);

    // Everything 1.4's layout: resource ids for the default names, a numeric
    // key, the old column set.
    let old = b"Name,Case,Whole Word,Path,Diacritics,Regex,Search,Macro,Key\r\n\"EVERYTHING\",0,0,0,0,0,,,0\r\n\"PICTURE\",0,0,0,0,0,\"ext:jpg\",\"pic\",0\r\n\"Mine\",1,0,0,1,1,\"^a\",,0\r\n";
    let f = Filters::read(old);
    assert_eq!(f.0.len(), 3);
    assert_eq!(f.0[0].name, "Everything");
    assert_eq!(f.0[1].name, "Image");
    assert_eq!(f.0[1].macro_name, "pic");
    assert_eq!(f.0[1].key, "");
    assert!(f.0[2].flags.case && f.0[2].flags.diacritics && f.0[2].flags.regex);
    assert!(!f.0[2].flags.path);
    assert_eq!(Filters::read(b"Search\r\nx\r\n").0, []);
}

#[test]
fn macro_text_carries_the_settings() {
    let f = Filter {
        search: "a b".into(),
        flags: MatchFlags {
            case: true,
            whole_word: true,
            ..MatchFlags::default()
        },
        ..Filter::default()
    };
    assert_eq!(f.macro_text(), "case:ww:<a b>");
    let r = Filter {
        search: "^a\"b$".into(),
        flags: MatchFlags {
            regex: true,
            ..MatchFlags::default()
        },
        ..Filter::default()
    };
    assert_eq!(r.macro_text(), "regex:\"^a&quot:b$\"");
    assert_eq!(
        Filter {
            search: "x".into(),
            ..Filter::default()
        }
        .macro_text(),
        "x"
    );
}

#[test]
fn bookmarks_round_trip_and_keep_unknown_columns() {
    let data = "Name,Type,Folder,Case,Whole Word,Path,Diacritic,Prefix,Suffix,Ignore Punctuation,Ignore Whitespace,Regex,Search,Filter,Columns,Sort,Descending,View,Index,File List,Host,Link Type,Macro,Key,Icon\r\n\"Reports\",0,\"Work\",1,0,0,0,0,0,0,0,0,\"report ext:pdf\",\"Document\",\"\",\"Date Modified\",1,0,0,\"\",\"\",0,\"rep\",0,\"\"\r\n";
    let b = Bookmarks::read(data.as_bytes());
    assert_eq!(b.0.len(), 1);
    let r = &b.0[0];
    assert_eq!(r.name, "Reports");
    assert_eq!(r.folder, "Work");
    assert!(r.flags.case);
    assert_eq!(r.search, "report ext:pdf");
    assert_eq!(r.filter, "Document");
    assert_eq!(r.sort, "Date Modified");
    assert!(r.descending);
    assert_eq!(r.macro_name, "rep");
    assert_eq!(r.key, "");
    let extra: Vec<&str> = r.extra.iter().map(|(h, _)| h.as_str()).collect();
    assert_eq!(
        extra,
        [
            "Type",
            "Columns",
            "View",
            "Index",
            "File List",
            "Host",
            "Link Type",
            "Icon"
        ]
    );
    assert_eq!(Bookmarks::read(&b.write()), b);
    assert_eq!(b.find("reports").unwrap().name, "Reports");

    // 1.4: `Sort Ascending` instead of `Descending`.
    let old =
        b"Name,Search,Sort,Sort Ascending\r\n\"A\",\"x\",\"Size\",0\r\n\"B\",\"y\",\"Name\",1\r\n";
    let b = Bookmarks::read(old);
    assert!(b.0[0].descending);
    assert!(!b.0[1].descending);
}

#[test]
fn search_history_records_prunes_and_suggests() {
    const DAY: u64 = 864_000_000_000;
    let mut h = SearchHistory::default();
    h.record("report", 10 * DAY);
    h.record("  ", 10 * DAY);
    h.record("repo", 11 * DAY);
    h.record("report", 12 * DAY);
    h.record("Readme", 13 * DAY);
    assert_eq!(h.0.len(), 3);
    assert_eq!(h.0[1].search, "report");
    assert_eq!(h.0[1].count, 2);
    assert_eq!(h.suggestions("rep", 10), ["report", "repo"]);
    assert_eq!(h.suggestions("RE", 1), ["report"]);
    assert_eq!(h.suggestions("", 2), ["Readme", "report"]);
    assert_eq!(h.suggestions("report", 10), Vec::<String>::new());
    let by_name: Vec<String> = h
        .sorted(HistoryOrder::Search)
        .into_iter()
        .map(|r| r.search)
        .collect();
    assert_eq!(by_name, ["Readme", "repo", "report"]);
    let by_count: Vec<String> = h
        .sorted(HistoryOrder::Count)
        .into_iter()
        .map(|r| r.search)
        .collect();
    assert_eq!(by_count[0], "report");

    let back = SearchHistory::read(&h.write());
    assert_eq!(back, h);
    assert!(
        h.write()
            .starts_with(b"Search,Search Count,Last Search Date\r\n\"repo\",1,")
    );

    h.prune(13 * DAY, 1);
    let left: Vec<&str> = h.0.iter().map(|r| r.search.as_str()).collect();
    assert_eq!(left, ["report", "Readme"]);
    h.prune(100 * DAY, 0);
    assert_eq!(h.0.len(), 2);
}

#[test]
fn run_history_counts_by_path_ignoring_case() {
    let mut h = RunHistory::default();
    h.record_run("C:\\Users\\Me\\a.txt", 5);
    h.record_run("c:/users/me/A.TXT", 7);
    h.record_run("C:\\", 8);
    assert_eq!(h.len(), 2);
    let a = h.get("C:\\users\\me\\a.txt").unwrap();
    assert_eq!(
        (a.count, a.last, a.path.as_str()),
        (2, 7, "C:\\Users\\Me\\a.txt")
    );
    assert_eq!(h.get("c:").unwrap().count, 1);
    h.set_count("D:\\x", 9, 3);
    assert_eq!(h.list()[0].path, "D:\\x");
    h.set_count("D:\\x", 0, 3);
    assert!(h.get("d:\\x").is_none());
    let back = RunHistory::read(&h.write());
    assert_eq!(back, h);
    assert!(
        h.write()
            .starts_with(b"Filename,Run Count,Last Run Date\r\n\"C:\\Users\\Me\\a.txt\",2,7\r\n")
    );
    h.prune(3 * 864_000_000_000, 1);
    assert!(h.is_empty());
}

#[test]
fn user_macros_round_trip() {
    let m = UserMacros(vec![UserMacro {
        name: "big".into(),
        search: "size:>$param:mb".into(),
    }]);
    assert_eq!(UserMacros::read(&m.write()), m);
    assert_eq!(m.write(), b"Name,Search\r\n\"big\",\"size:>$param:mb\"\r\n");
}

fn store() -> Store {
    let mut s = Store::default();
    let c = s
        .insert_root(Name::new("C:").unwrap(), &Meta::UNKNOWN)
        .unwrap();
    for n in [
        "song.mp3",
        "Song.flac",
        "report.pdf",
        "photo.jpg",
        "notes.txt",
    ] {
        s.insert(c, Name::new(n).unwrap(), Kind::File, &Meta::UNKNOWN)
            .unwrap();
    }
    s.insert(c, Name::new("songs").unwrap(), Kind::Folder, &Meta::UNKNOWN)
        .unwrap();
    s
}

fn names(store: &Store, q: &Query) -> Vec<String> {
    let mut v: Vec<String> = q
        .search(store, &CancelToken::never())
        .unwrap()
        .iter()
        .map(|id| store.name(id).to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

#[test]
fn macros_from_the_lists_search_like_their_filters() {
    let s = store();
    let mut filters = Filters::defaults();
    filters.0.push(Filter {
        name: "Case songs".into(),
        search: "Song".into(),
        flags: MatchFlags {
            case: true,
            ..MatchFlags::default()
        },
        macro_name: "csong".into(),
        ..Filter::default()
    });
    let table = macro_table(
        &UserMacros(vec![UserMacro {
            name: "audio".into(),
            search: "ext:flac".into(),
        }]),
        &filters,
        &Bookmarks::default(),
    );
    let o = SearchOptions::default();
    let q = |t: &str| Query::parse(&table.expand(t), &o);
    // Macros.csv wins over the Audio filter's `audio`.
    assert_eq!(names(&s, &q("audio:")), ["Song.flac"]);
    assert_eq!(names(&s, &q("::audio:")), ["Song.flac", "song.mp3"]);
    assert_eq!(names(&s, &q("csong:")), ["Song.flac"]);
    assert_eq!(names(&s, &q("zip:|doc:")), ["notes.txt", "report.pdf"]);
}

#[test]
fn a_filter_restricts_the_search_and_is_not_highlighted() {
    let s = store();
    let o = SearchOptions::default();
    let audio = Filters::defaults().find("audio").unwrap().clone();
    let filter = Query::parse(&audio.search, &audio.flags.apply(&o));
    let q = Query::parse("song", &o).filtered(&filter);
    assert_eq!(names(&s, &q), ["Song.flac", "song.mp3"]);
    let h = crate::results::Highlighter::new(&q);
    assert!(!h.is_empty());
    // An empty search shows the filter's results.
    assert_eq!(
        names(&s, &Query::parse("", &o).filtered(&filter)),
        ["Song.flac", "song.mp3"]
    );
    // The Everything filter changes nothing.
    let all = Query::parse("", &o);
    assert_eq!(names(&s, &Query::parse("song", &o).filtered(&all)).len(), 3);
    // Folder filter.
    let folder = Query::parse("folder:", &o);
    assert_eq!(
        names(&s, &Query::parse("song", &o).filtered(&folder)),
        ["songs"]
    );
    // A filtered query narrows the same query with the same filter, so typing
    // refines.
    let longer = Query::parse("songs", &o).filtered(&folder);
    assert!(longer.narrows(&Query::parse("song", &o).filtered(&folder)));
}

#[test]
fn global_regex_toggle_makes_the_text_one_regex() {
    let s = store();
    let o = SearchOptions {
        regex: true,
        ..SearchOptions::default()
    };
    assert_eq!(
        names(&s, &Query::parse("^song\\.(mp3|flac)$", &o)),
        ["Song.flac", "song.mp3"]
    );
    // Spaces and operators are part of the pattern.
    assert_eq!(
        names(&s, &Query::parse("^no|^ph", &o)),
        ["notes.txt", "photo.jpg"]
    );
    assert_eq!(
        names(&s, &Query::parse("song songs", &o)),
        Vec::<String>::new()
    );
    assert_eq!(names(&s, &Query::parse("", &o)).len(), 7);
}

#[test]
fn run_history_finds_its_entries() {
    let s = store();
    let mut h = RunHistory::default();
    h.record_run("c:\\SONG.MP3", 1);
    h.record_run("C:\\song.mp3", 2);
    h.record_run("C:\\gone.txt", 3);
    h.record_run("C:\\songs", 4);
    let e = h.entries(&s);
    let mut found: Vec<(String, u64)> = e
        .iter()
        .map(|(id, r)| (s.full_path(*id), r.count))
        .collect();
    found.sort();
    assert_eq!(
        found,
        [("C:\\song.mp3".to_owned(), 2), ("C:\\songs".to_owned(), 1)]
    );
}
