use super::*;
use crate::index::store::{ColumnConfig, EntryId, Meta, NameBuf, NameError, Store, UNKNOWN_U64};

fn read(text: &str) -> (Store, EfuReport) {
    read_with(
        text,
        ColumnConfig {
            date_accessed: false,
            ..ColumnConfig::ALL
        },
        None,
    )
}

fn read_with(text: &str, columns: ColumnConfig, base: Option<&str>) -> (Store, EfuReport) {
    read_efu(
        text.as_bytes(),
        &EfuReadOptions {
            columns,
            base_dir: base.map(str::to_string),
        },
    )
    .unwrap()
}

fn find(store: &Store, path: &str) -> EntryId {
    store
        .iter()
        .find(|&e| store.full_path(e) == path)
        .unwrap_or_else(|| panic!("{path} not in {:?}", paths(store)))
}

fn paths(store: &Store) -> Vec<String> {
    store.iter().map(|e| store.full_path(e)).collect()
}

fn written(store: &Store) -> String {
    let mut out = Vec::new();
    write_efu(store, &mut out).unwrap();
    String::from_utf8(out).unwrap()
}

#[test]
fn voidtools_example() {
    let (s, report) = read(
        "Filename,Size,Date Modified,Date Created,Attributes\r\n\
         \"C:\\Folder\\File.txt\",1024,132537600000000000,,32\r\n\
         \"C:\\Folder\\Subfolder\\\",,,2026-09-23T21:31:00,16\r\n",
    );
    assert_eq!(report.rows, 2);
    assert_eq!(report.reconstructed_folders, 2);
    assert_eq!(
        paths(&s),
        [
            "C:",
            "C:\\Folder",
            "C:\\Folder\\File.txt",
            "C:\\Folder\\Subfolder"
        ]
    );
    let file = find(&s, "C:\\Folder\\File.txt");
    assert_eq!(s.size(file), Some(1024));
    assert_eq!(s.date_modified(file), Some(132_537_600_000_000_000));
    assert_eq!(s.date_created(file), None);
    assert_eq!(s.attributes(file), Some(32));
    let sub = find(&s, "C:\\Folder\\Subfolder");
    assert!(s.is_folder(sub) && !s.is_reconstructed(sub));
    assert!(s.date_created(sub).is_some());
    assert!(s.is_reconstructed(find(&s, "C:")));
    assert!(s.is_reconstructed(find(&s, "C:\\Folder")));
    assert_eq!(s.folder_size(find(&s, "C:")), Some(1024));
}

#[test]
fn header_is_required() {
    let opts = EfuReadOptions::default();
    assert_eq!(read_efu(b"", &opts).unwrap_err(), EfuError::MissingHeader);
    assert_eq!(
        read_efu(b"Size,Attributes\r\n1,2\r\n", &opts).unwrap_err(),
        EfuError::MissingFilenameColumn
    );
    // A header alone is an empty list.
    let (s, r) = read_efu(b"Filename\r\n", &opts).unwrap();
    assert!(s.is_empty() && r.rows == 0);
}

#[test]
fn optional_unknown_and_repeated_columns() {
    let (s, report) =
        read("\u{FEFF}filename,Rating,SIZE,Size\n\"C:\\a.txt\",5,1,2\n\nC:\\b.txt,,,\n");
    assert_eq!(report.ignored_columns, ["Rating"]);
    assert_eq!(report.rows, 2, "blank lines are not rows");
    assert_eq!(
        s.size(find(&s, "C:\\a.txt")),
        Some(2),
        "the last Size column wins"
    );
    assert_eq!(s.size(find(&s, "C:\\b.txt")), None);
    assert_eq!(s.date_modified(find(&s, "C:\\a.txt")), None);
    assert_eq!(
        s.folder_size(find(&s, "C:")),
        Some(2),
        "unknown sizes count as 0"
    );
}

#[test]
fn relative_dot_and_root_relative_names() {
    let text = "Filename\r\n\
                a.txt\r\n\
                sub\\b.txt\r\n\
                .\\sub\\..\\c.txt\r\n\
                ..\\up.txt\r\n\
                \\top.txt\r\n\
                sub/d/\r\n";
    let (s, report) = read_with(text, ColumnConfig::DEFAULT, Some("D:\\Lists"));
    assert_eq!(report.skipped_rows, 0);
    let mut p = paths(&s);
    p.sort();
    assert_eq!(
        p,
        [
            "D:",
            "D:\\Lists",
            "D:\\Lists\\a.txt",
            "D:\\Lists\\c.txt",
            "D:\\Lists\\sub",
            "D:\\Lists\\sub\\b.txt",
            "D:\\Lists\\sub\\d",
            "D:\\top.txt",
            "D:\\up.txt",
        ]
    );
    assert!(s.is_folder(find(&s, "D:\\Lists\\sub\\d")));
    // Without a base folder those rows are skipped.
    let (s, report) = read_with(text, ColumnConfig::DEFAULT, None);
    assert!(s.is_empty());
    assert_eq!(report.skipped_rows, 6);
    assert_eq!(report.first_skipped[0].line, 2);
    assert_eq!(
        report.first_skipped[0].reason,
        SkipReason::RelativeWithoutBase
    );
    assert_eq!(
        read_efu(
            b"Filename\r\n",
            &EfuReadOptions {
                base_dir: Some("relative".into()),
                ..EfuReadOptions::default()
            }
        )
        .unwrap_err(),
        EfuError::BadBaseDir
    );
}

#[test]
fn folders_by_trailing_separator_or_attribute() {
    let (s, _) = read(
        "Filename,Attributes\r\n\
         C:\\one\\,\r\n\
         C:\\two/,32\r\n\
         C:\\three,0x10\r\n\
         C:\\four,16\r\n\
         C:\\five,32\r\n\
         \\\\server\\share\\x.txt,32\r\n",
    );
    for f in ["C:\\one", "C:\\two", "C:\\three", "C:\\four"] {
        assert!(s.is_folder(find(&s, f)), "{f}");
    }
    assert!(!s.is_folder(find(&s, "C:\\five")));
    let unc = find(&s, "\\\\server\\share");
    assert!(s.is_root(unc) && s.is_reconstructed(unc));
    assert!(!s.is_folder(find(&s, "\\\\server\\share\\x.txt")));
}

#[test]
fn duplicates_last_wins_case_insensitively() {
    let (s, report) = read(
        "Filename,Size\r\n\
         C:\\Dir\\a.txt,1\r\n\
         C:\\dir\\b.txt,2\r\n\
         c:\\DIR\\A.TXT,3\r\n\
         C:\\Dir\\\r\n",
    );
    assert_eq!(report.duplicate_rows, 1);
    assert_eq!(report.build.duplicate_keys, 2, "A.TXT and the Dir row");
    assert_eq!(
        paths(&s),
        ["C:", "C:\\Dir", "C:\\Dir\\A.TXT", "C:\\Dir\\b.txt"],
        "the last row's name wins, the first position stays"
    );
    assert!(!s.is_reconstructed(find(&s, "C:\\Dir")));
    assert_eq!(s.folder_size(find(&s, "C:\\Dir")), Some(5));
}

#[test]
fn quoting_commas_and_non_ascii() {
    let (s, _) = read(
        "Filename,Size\r\n\
         \"C:\\a, b\\\"\"q\"\".txt\",7\r\n\
         \"C:\\Документ\\文件 😀.txt\",8\r\n",
    );
    assert_eq!(s.size(find(&s, "C:\\a, b\\\"q\".txt")), Some(7));
    assert_eq!(s.size(find(&s, "C:\\Документ\\文件 😀.txt")), Some(8));
}

#[test]
fn bad_rows_are_skipped_not_fatal() {
    let long = "x".repeat(256);
    let text =
        format!("Filename,Size\r\n,5\r\nC:\\{long}\\f.txt,1\r\n\\\\server\r\nC:\\ok.txt,1\r\n");
    let (s, report) = read(&text);
    assert_eq!(paths(&s), ["C:", "C:\\ok.txt"]);
    assert_eq!(report.skipped_rows, 3);
    assert_eq!(report.first_skipped[0].reason, SkipReason::EmptyFilename);
    assert_eq!(
        report.first_skipped[1].reason,
        SkipReason::Name(NameError::TooLong { utf16_units: 256 })
    );
    assert_eq!(report.first_skipped[2].reason, SkipReason::BadPath);
}

#[test]
fn file_used_as_folder_orphans_its_children() {
    let (s, report) = read("Filename\r\nC:\\a\\b.txt\r\nC:\\a\r\n");
    assert_eq!(paths(&s), ["C:", "C:\\a"]);
    assert!(!s.is_folder(find(&s, "C:\\a")));
    assert_eq!(report.build.orphans.len(), 1);
    assert_eq!(report.build.dropped, 1);
}

#[test]
fn folder_sizes_in_the_file_are_ignored() {
    let (s, _) = read("Filename,Size\r\nC:\\d\\,999\r\nC:\\d\\f,10\r\n");
    assert_eq!(s.folder_size(find(&s, "C:\\d")), Some(10));
}

#[test]
fn writes_es_export_format() {
    let (s, _) = read(
        "Filename,Size,Date Modified,Date Created,Attributes\r\n\
         \"C:\\\",,,,16\r\n\
         \"C:\\Dir\\\",,5,6,17\r\n\
         \"C:\\Dir\\a \"\"x\"\".txt\",10,7,,32\r\n\
         \"C:\\b.txt\",,,,\r\n",
    );
    assert_eq!(
        written(&s),
        "Filename,Size,Date Modified,Date Created,Attributes\r\n\
         \"C:\\\",,,,16\r\n\
         \"C:\\Dir\\\",,5,6,17\r\n\
         \"C:\\b.txt\",,,,0\r\n\
         \"C:\\Dir\\a \"\"x\"\".txt\",10,7,,32\r\n"
    );
    let mut default = Store::new(ColumnConfig::DEFAULT);
    let root = default
        .insert_root(
            crate::index::store::Name::new("C:").unwrap(),
            &Meta::UNKNOWN,
        )
        .unwrap();
    let lone = NameBuf::from_utf16(&[0x61, 0xD800]).unwrap();
    default
        .insert(
            root,
            lone.as_name(),
            crate::index::store::Kind::File,
            &Meta {
                size: 3,
                date_modified: UNKNOWN_U64,
                ..Meta::UNKNOWN
            },
        )
        .unwrap();
    assert_eq!(
        written(&default),
        "Filename,Size,Date Modified,Attributes\r\n\"C:\\\",,,16\r\n\"C:\\a\u{FFFD}\",3,,0\r\n"
    );
}

#[test]
fn reconstructed_folders_are_not_written_and_round_trip() {
    let text = "Filename,Size,Date Modified,Date Created,Attributes\r\n\
                \"C:\\x\\y\\f.txt\",1,2,3,32\r\n\
                \"C:\\x\\g.txt\",4,5,6,32\r\n\
                \"D:\\\",,7,8,16\r\n";
    let (s, _) = read(text);
    let out = written(&s);
    assert!(!out.contains("\"C:\\\""), "{out}");
    let (again, _) = read(&out);
    // Same entries; ids may differ because reconstructed folders are created
    // where they are first needed.
    let content = |s: &Store| {
        let mut v: Vec<_> = s
            .iter()
            .map(|e| (s.full_path(e), s.flags(e), format!("{:?}", s.meta(e))))
            .collect();
        v.sort();
        v
    };
    assert_eq!(content(&again), content(&s));
}
