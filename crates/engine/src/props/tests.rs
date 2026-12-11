//! M3.1e: the property catalog, property functions, columns and `$stem:`.

use super::*;
use crate::index::store::{Kind, Meta, Name};
use crate::query::{Query, SearchOptions, naive};

/// `C:\Pics` with photo pairs, `C:\Docs` with two files and a folder.
fn build() -> Store {
    let mut store = Store::default();
    let root = store
        .insert_root(Name::new("C:").expect("name"), &Meta::UNKNOWN)
        .expect("root");
    let folder = |store: &mut Store, parent, name: &str| {
        store
            .insert(
                parent,
                Name::new(name).expect("name"),
                Kind::Folder,
                &Meta::UNKNOWN,
            )
            .expect("folder")
    };
    let file = |store: &mut Store, parent, name: &str, size: u64| {
        let meta = Meta {
            size,
            ..Meta::UNKNOWN
        };
        store
            .insert(parent, Name::new(name).expect("name"), Kind::File, &meta)
            .expect("file")
    };
    let pics = folder(&mut store, root, "Pics");
    for (i, n) in [
        "a.jpg",
        "A.RAW",
        "b.jpg",
        "c.raw",
        "x[1].jpg",
        "x[1].raw",
        "d.jpg",
        "d.jpg.raw",
    ]
    .iter()
    .enumerate()
    {
        file(&mut store, pics, n, 100 * (i as u64 + 1));
    }
    let docs = folder(&mut store, root, "Docs");
    file(&mut store, docs, "größe.txt", 5);
    file(&mut store, docs, "notes", 7);
    let sub = folder(&mut store, docs, "notes.d");
    file(&mut store, sub, "deep.txt", 1);
    store
}

fn run(text: &str) -> Vec<String> {
    let store = build();
    let o = SearchOptions::default();
    let fast = Query::parse(text, &o)
        .search(&store, &CancelToken::never())
        .expect("not cancelled")
        .to_ids();
    assert_eq!(
        fast,
        naive::evaluate(&store, text, &o),
        "optimised vs naive for {text:?}"
    );
    let mut v: Vec<String> = fast
        .iter()
        .map(|&i| store.name(EntryId::new(i)).to_string())
        .collect();
    v.sort();
    v
}

fn expect(text: &str, want: &[&str]) {
    let mut want: Vec<String> = want.iter().map(|s| (*s).to_owned()).collect();
    want.sort();
    assert_eq!(run(text), want, "query {text:?}");
}

fn everything() -> Vec<String> {
    run("")
}

#[test]
fn catalog_matches_the_headers() {
    assert_eq!(all().len(), 418);
    assert_eq!(names().count(), 572);
    for (i, p) in all().iter().enumerate() {
        assert_eq!(usize::from(p.id.0), i);
        assert_eq!(info(p.id), p);
    }
    let size_on_disk = info(ids::SIZE_ON_DISK);
    assert_eq!((size_on_disk.id.0, size_on_disk.name), (41, "size-on-disk"));
    assert_eq!(size_on_disk.kind, PropertyKind::Size);
    assert_eq!(info(ids::LENGTH).kind, PropertyKind::Duration);
    assert_eq!(info(ids::TOTAL_EDITING_TIME).kind, PropertyKind::Duration);
    assert_eq!(info(ids::DATE_TAKEN).kind, PropertyKind::Date);
    assert_eq!(info(ids::DATE_MODIFIED_TIME).kind, PropertyKind::Number);
    assert_eq!(info(ids::WIDTH).kind, PropertyKind::Number);
    assert_eq!(info(ids::TITLE).kind, PropertyKind::Text);
    assert_eq!(info(ids::SHA256).kind, PropertyKind::Bytes);
    assert_eq!(info(ids::SEPARATOR).kind, PropertyKind::None);
    assert_eq!(
        info(ids::NAME).value_type,
        ValueType::PstringStringReference
    );
    let dates = all()
        .iter()
        .filter(|p| p.kind == PropertyKind::Date)
        .count();
    assert_eq!(dates, 16);
}

#[test]
fn names_ignore_case_and_dashes() {
    for n in [
        "size-on-disk",
        "SizeOnDisk",
        "SIZE-ON-DISK",
        "s-i-z-e-o-n-disk",
    ] {
        assert_eq!(lookup(n), Some(ids::SIZE_ON_DISK), "{n}");
    }
    assert_eq!(lookup("length"), Some(ids::LENGTH));
    assert_eq!(lookup("duration"), Some(ids::LENGTH));
    assert_eq!(lookup("dm"), Some(ids::DATE_MODIFIED));
    assert_eq!(lookup("no-such-property"), None);
    // Every name finds its own id.
    for (name, id) in names() {
        assert_eq!(lookup(name), Some(id), "{name}");
    }
}

/// The committed catalog is what the generator makes of the headers (when
/// the local reference copy is there).
#[test]
fn catalog_is_generated() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/src-es/ES-1.1.1.40/src");
    let read = |n: &str| std::fs::read_to_string(dir.join(n)).ok();
    let (Some(h), Some(m)) = (read("Everything3.h"), read("property_name_to_id_macro.h")) else {
        return;
    };
    let fresh = generate::generate(&h, &m).expect("headers parse");
    let committed = include_str!("catalog.rs");
    assert!(
        fresh == committed.replace("\r\n", "\n"),
        "catalog.rs is stale: run the gen_props example"
    );
}

#[test]
fn every_name_is_a_function() {
    use crate::query::lex::lookup_function;
    for (name, id) in names() {
        let f = lookup_function(name);
        if generate::key(name).len() < 2 {
            // Drive letters and `$0:` captures.
            assert_eq!(f, None, "{name}");
            continue;
        }
        let f = f.unwrap_or_else(|| panic!("{name} is no function"));
        if let Function::Property(p) = f {
            assert_eq!(p, id, "{name}");
            // The type is shown and sorted (M3.4), not searched yet.
            if id != ids::TYPE {
                assert_eq!(source(id), Source::NotIndexed, "{name}");
            }
        }
    }
    assert_eq!(
        lookup_function("width"),
        Some(Function::Property(ids::WIDTH))
    );
    assert_eq!(lookup_function("stem"), Some(Function::Stem));
    assert_eq!(
        lookup_function("long-name"),
        Some(Function::Property(ids::LONG_NAME))
    );
    assert_eq!(lookup_function("parent-path"), Some(Function::ParentPath));
    assert_eq!(
        lookup_function("sibling-file-count"),
        Some(Function::SiblingCount(Kinds::Files))
    );
}

#[test]
fn properties_without_values() {
    // D-046: not gathered, so unknown for every entry.
    for q in [
        "width:>100",
        "width:",
        "width:abc",
        "size-on-disk:>1mb",
        "length:>3m",
        "date-taken:2024",
        "date-taken:2024-*",
        "title:report",
        "sha256:00",
        "dimensions:800x600",
        "aspect-ratio:1.5",
    ] {
        expect(q, &[]);
    }
    let all = everything();
    for q in [
        "width:unknown",
        "width:unknown;>100",
        "length:unknown",
        "size-on-disk:unknown",
        "date-taken:unknown",
    ] {
        assert_eq!(run(q), all, "{q}");
    }
    expect("!width:>100 notes.d", &["notes.d"]);
    // A drive stays a drive; `c:` is also the column C.
    assert_eq!(run("c:"), all);
}

#[test]
fn computed_properties() {
    // `ö` and `ß` are two bytes each.
    expect("name-length-in-utf8-bytes:9", &["d.jpg.raw"]);
    expect("name-length:9", &["größe.txt", "d.jpg.raw"]);
    expect("name-length-in-utf8-bytes:11", &["größe.txt"]);
    // `C:\Docs\notes.d\deep.txt` is 24 bytes, `C:\Docs\notes` 13.
    expect("path-and-name-length-in-utf-8-bytes:24", &["deep.txt"]);
    expect("full-path-utf-8-byte-length:13 notes", &["notes"]);
    expect("sibling-count:2", &["größe.txt", "notes", "notes.d"]);
    expect(
        "sibling-folder-count:1",
        &["Docs", "Pics", "größe.txt", "notes"],
    );
    // The roots are siblings of each other (M3.2c, as Everything).
    expect("sibling-file-count:0", &["C:", "Docs", "Pics", "deep.txt"]);
    expect("sibling-count:7 x", &["x[1].jpg", "x[1].raw"]);
    expect("sibling-count:unknown", &[]);
    expect("folder-depth:1", &["Pics", "Docs"]);
    expect("stem:notes", &["notes", "notes.d"]);
    // Everything finds nothing for `long-name:` in a file list (M3.2c).
    expect("long-name:deep", &[]);
    expect("parent-name:notes.d", &["deep.txt"]);
}

#[test]
fn stem_substitution_in_sibling() {
    // FN-040: photos with a raw file next to them.
    expect("ext:jpg sibling:$stem:.raw", &["a.jpg", "x[1].jpg"]);
    // The stem of `d.jpg.raw` is `d.jpg`.
    expect("sibling-file:$stem:", &["d.jpg.raw"]);
    expect("sibling-folder:$stem:", &[]);
    // Values are literal: `[1]` in a stem is no class.
    expect(
        "wildcards:ext:raw sibling:$stem:.jpg",
        &["A.RAW", "x[1].raw"],
    );
    // Wildcards in the template's own text.
    expect(
        "sibling:$stem:.*",
        &["a.jpg", "A.RAW", "x[1].jpg", "x[1].raw", "d.jpg", "notes"],
    );
    expect("sibling:$stem:.r*", &["a.jpg", "x[1].jpg"]);
    expect("ext:raw sibling:$stem:.j?g", &["A.RAW", "x[1].raw"]);
    expect("ext:jpg case:sibling:$stem:.raw", &["x[1].jpg"]);
    expect("sibling-folder:$name:.d", &["notes"]);
    // An unknown name or a capture stays text.
    expect("sibling:$nosuch:.raw", &[]);
    expect("!sibling:$stem:.raw ext:jpg", &["b.jpg", "d.jpg"]);
}

#[test]
fn templates() {
    assert_eq!(Template::parse("plain"), None);
    assert_eq!(Template::parse("$0:x"), None);
    assert_eq!(Template::parse("$nosuch:x"), None);
    assert_eq!(Template::parse("$stem"), None);
    let t = Template::parse("a$stem:b$ext:").expect("template");
    assert_eq!(t.literal_text(), "ab");
    let store = build();
    let x = store
        .iter()
        .find(|&e| store.name(e).to_string() == "x[1].jpg")
        .expect("x");
    assert_eq!(t.expand(&store, x, false), "ax\0[1\0]bjpg");
    assert_eq!(t.expand(&store, x, true), "ax\\[1\\]bjpg");
    let n = Template::parse("$name-length:").expect("template");
    assert_eq!(n.expand(&store, x, false), "8");
}

#[test]
fn columns_read_and_sort() {
    let store = build();
    let cancel = CancelToken::never();
    let name = |i: u32| store.name(EntryId::new(i)).to_string();
    let files: Vec<u32> = store
        .iter()
        .filter(|&e| !store.is_folder(e) && store.parent(e).is_some())
        .map(EntryId::as_u32)
        .collect();
    let sorted = |id: PropertyId, desc: bool| {
        let c = Column::new(&store, id, &cancel).expect("column");
        let mut v = files.clone();
        c.sort(&store, &mut v, desc);
        v.into_iter().map(name).collect::<Vec<_>>()
    };
    let size = sorted(ids::SIZE, false);
    assert_eq!(&size[..3], ["deep.txt", "größe.txt", "notes"]);
    let size_desc = sorted(ids::SIZE, true);
    assert_eq!(size_desc[0], "d.jpg.raw");
    // Text ignoring case; equal values by name.
    let ext = sorted(ids::EXTENSION, false);
    assert_eq!(&ext[..4], ["notes", "a.jpg", "b.jpg", "d.jpg"]);
    // Counts need a pass; unknown values (not gathered) keep name order.
    let sib = sorted(ids::SIBLING_COUNT, false);
    assert_eq!(&sib[..3], ["deep.txt", "größe.txt", "notes"]);
    assert_eq!(sorted(ids::WIDTH, true), sorted(ids::NAME, false));
    let c = Column::new(&store, ids::SIBLING_FILE_COUNT, &cancel).expect("column");
    let deep = store
        .iter()
        .find(|&e| store.name(e).to_string() == "deep.txt")
        .expect("deep");
    assert_eq!(c.value(&store, deep), Value::Number(0));
    let c = Column::new(&store, ids::STEM, &cancel).expect("column");
    assert_eq!(c.value(&store, deep), Value::Text("deep".into()));
    let c = Column::new(&store, ids::PARENT_PATH, &cancel).expect("column");
    assert_eq!(
        c.value(&store, deep),
        Value::Text("C:\\Docs\\notes.d".into())
    );
    let root = store.roots().next().expect("root");
    assert_eq!(c.value(&store, root), Value::Unknown);
    let c = Column::new(&store, ids::FULL_PATH_LENGTH_IN_UTF8_BYTES, &cancel).expect("column");
    assert_eq!(c.value(&store, deep), Value::Number(24));
    let c = Column::new(&store, ids::SIZE_ON_DISK, &cancel).expect("column");
    assert_eq!(c.value(&store, deep), Value::Unknown);
}
