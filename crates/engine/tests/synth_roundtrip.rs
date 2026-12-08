//! The synthetic tree through the engine: records into a store, EFU into a
//! store, and a store back out as EFU must all agree exactly.
//!
//! The default run uses a 50 000-entry tree. The 1M round trip is `#[ignore]`d
//! because a debug build of the engine needs about 13 s for it (2.4 s in release); run it
//! with `cargo test -p gf-engine --release --test synth_roundtrip -- --ignored`.

use gf_engine::efu::{EfuReadOptions, read_efu, write_efu};
use gf_engine::index::store::{
    BuildEntry, BuildReport, ColumnConfig, EntryId, Kind, Meta, Name, Store, StoreBuilder,
    UNKNOWN_U64,
};
use gf_testkit::synth::{SynthSpec, SynthTree};

/// The columns an EFU file carries.
const EFU_COLUMNS: ColumnConfig = ColumnConfig {
    date_accessed: false,
    ..ColumnConfig::ALL
};

fn build(tree: &SynthTree, columns: ColumnConfig) -> (Store, BuildReport) {
    let mut builder = StoreBuilder::with_capacity(columns, tree.len());
    for e in tree.iter() {
        builder
            .add(BuildEntry {
                key: e.key,
                parent: e.parent,
                name: Name::new(e.name).expect("synthetic names are valid"),
                kind: if e.is_folder {
                    Kind::Folder
                } else {
                    Kind::File
                },
                meta: Meta {
                    size: e.size.unwrap_or(UNKNOWN_U64),
                    date_modified: e.date_modified,
                    date_created: e.date_created,
                    date_accessed: UNKNOWN_U64,
                    attributes: e.attributes,
                },
                reconstructed: false,
            })
            .expect("fits");
    }
    builder.build()
}

fn round_trip(spec: SynthSpec) {
    let tree = spec.generate().unwrap();
    let efu = tree.efu_bytes();

    let (from_records, report) = build(&tree, EFU_COLUMNS);
    assert_eq!(report.entries, tree.len());
    assert!(report.orphans.is_empty() && report.dropped == 0 && report.duplicate_keys == 0);

    // The synthetic tree is already parent-first, so ids equal keys.
    for i in [0, 1, tree.len() / 2, tree.len() - 1] {
        assert_eq!(
            from_records.full_path(EntryId::new(i as u32)),
            tree.full_path(i)
        );
    }

    let (from_efu, efu_report) = read_efu(
        &efu,
        &EfuReadOptions {
            columns: EFU_COLUMNS,
            base_dir: None,
        },
    )
    .unwrap();
    assert_eq!(efu_report.rows, tree.len());
    assert_eq!(efu_report.skipped_rows, 0, "{:?}", efu_report.first_skipped);
    assert_eq!(efu_report.duplicate_rows, 0);
    assert_eq!(efu_report.reconstructed_folders, 0);
    assert!(
        from_efu == from_records,
        "EFU and records give different stores"
    );

    let mut written = Vec::with_capacity(efu.len());
    write_efu(&from_efu, &mut written).unwrap();
    assert!(written == efu, "write_efu differs from the generator's EFU");

    // Folder sizes: the roots hold every file's size.
    let total: u64 = tree.iter().filter_map(|e| e.size).sum();
    let roots: u64 = from_efu
        .roots()
        .map(|r| from_efu.folder_size(r).unwrap())
        .sum();
    assert_eq!(roots, total);
}

#[test]
fn round_trip_50k() {
    round_trip(SynthSpec::new(50_000));
}

#[test]
#[ignore = "about 13 s in a debug build; run with --release"]
fn round_trip_1m() {
    round_trip(SynthSpec::ONE_MILLION);
}

#[test]
fn default_columns_drop_the_rest() {
    let tree = SynthSpec::SMALL.generate().unwrap();
    let (store, _) = build(&tree, ColumnConfig::DEFAULT);
    let id = EntryId::new(5);
    assert_eq!(store.date_created(id), None);
    assert_eq!(store.attributes(id), None);
    assert!(store.date_modified(id).is_some());
    let m = store.heap_bytes();
    assert_eq!(m.date_created + m.date_accessed + m.attributes, 0);
}
