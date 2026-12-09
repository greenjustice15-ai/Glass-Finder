//! Tests of the NTFS parsers and the MFT scan over hand-built records and
//! volume images (`fixture`).

use super::boot::BootSector;
use super::entries::{ApplyStats, NtfsBuilder, ROOT_RECORD, RecordChange, RecordState, VolumeMap};
use super::fixture::{self, Layout, Rec, fref, ft};
use super::record::{
    AttributeList, FileRecord, Namespace, ParseOptions, apply_fixups, parse_attribute_list,
};
use super::runs::{DataRun, decode_runs, encode_runs};
use super::usn::{FileId, Reason, UsnBuffer, UsnRecord, parse_record};
use super::volume::{MftVolume, ScanOptions, ScanProgress, ScanReport};
use super::{FileReference, ParseError};
use crate::index::snapshot;
use crate::index::store::{ColumnConfig, EntryId, Kind, Meta, NameBuf, Store};
use proptest::prelude::*;
use std::collections::BTreeMap;
use std::sync::OnceLock;
use std::sync::atomic::AtomicBool;

const RS: usize = 1024;

fn run(lcn: u64, clusters: u64) -> DataRun {
    DataRun {
        lcn: Some(lcn),
        clusters,
    }
}

// ----- records -------------------------------------------------------------------

#[test]
fn fixups_restore_the_stride_ends() {
    let rec = Rec::new(30, RS).si(0, 0).name(fref(5, 5), 3, "a.txt");
    let plain = rec.build_unprotected();
    let mut disk = rec.build();
    assert_ne!(plain, disk);
    assert_eq!(&disk[510..512], &[0x02, 0x01]);
    assert_eq!(&disk[1022..1024], &[0x02, 0x01]);
    apply_fixups(&mut disk).unwrap();
    // Everything but the array itself is back as before.
    assert_eq!(&disk[..0x30], &plain[..0x30]);
    assert_eq!(&disk[0x38..], &plain[0x38..]);

    // A record from memory comes fixed up already.
    let lenient = ParseOptions {
        fixups_may_be_applied: true,
        ..ParseOptions::default()
    };
    let from_disk = FileRecord::parse(&mut rec.build(), ParseOptions::default()).unwrap();
    let mut memory = disk.clone();
    assert_eq!(
        FileRecord::parse(&mut memory.clone(), ParseOptions::default()),
        Err(ParseError::FixupMismatch)
    );
    assert_eq!(FileRecord::parse(&mut memory, lenient).unwrap(), from_disk);
    assert_eq!(
        FileRecord::parse(&mut rec.build(), lenient).unwrap(),
        from_disk
    );
}

#[test]
fn a_torn_record_is_refused() {
    let mut disk = Rec::new(30, RS).si(0, 0).build();
    disk[1023] ^= 0xFF;
    assert_eq!(
        FileRecord::parse(&mut disk, ParseOptions::default()),
        Err(ParseError::FixupMismatch)
    );
}

#[test]
fn bad_and_empty_records_are_told_apart() {
    let mut zero = vec![0u8; RS];
    assert_eq!(
        FileRecord::parse(&mut zero, ParseOptions::default()),
        Err(ParseError::NotAFileRecord)
    );
    let mut baad = Rec::new(30, RS).build();
    baad[..4].copy_from_slice(b"BAAD");
    assert_eq!(
        FileRecord::parse(&mut baad, ParseOptions::default()),
        Err(ParseError::BadRecord)
    );
    let mut short = b"FILE".to_vec();
    assert!(matches!(
        FileRecord::parse(&mut short, ParseOptions::default()),
        Err(ParseError::Corrupt(_))
    ));
}

#[test]
fn parses_a_file_record() {
    let mut disk = Rec::new(32, RS)
        .seq(7)
        .si(10, 0x20)
        .name(fref(31, 2), 1, "Long File Name.txt")
        .name(fref(31, 2), 2, "LONGFI~1.TXT")
        .data(100)
        .stream("Zone.Identifier", 26)
        .build();
    let r = FileRecord::parse(&mut disk, ParseOptions::default()).unwrap();
    assert_eq!(r.record_number, Some(32));
    assert_eq!(r.sequence, 7);
    assert!(r.in_use());
    assert!(!r.is_directory());
    assert_eq!(r.base, None);
    let si = r.standard.unwrap();
    assert_eq!(
        (si.created, si.modified, si.accessed, si.attributes),
        (ft(10), ft(11), ft(12), 0x20)
    );
    assert_eq!(r.names.len(), 2);
    assert_eq!(r.names[1].namespace, Namespace::Dos);
    let listed: Vec<String> = r
        .listed_names()
        .map(|n| String::from_utf16(&n.name).unwrap())
        .collect();
    assert_eq!(listed, ["Long File Name.txt"]);
    assert_eq!(r.names[0].parent, fref(31, 2));
    // The named stream does not count as the file's data.
    let d = r.data.unwrap();
    assert_eq!((d.size, d.resident), (100, true));
    assert!(r.attribute_list.is_none());
}

#[test]
fn hard_links_keep_every_name() {
    let mut disk = Rec::new(34, RS)
        .si(0, 0x20)
        .name(fref(30, 1), 1, "linked file.txt")
        .name(fref(30, 1), 2, "LINKED~1.TXT")
        .name(fref(31, 1), 0, "Link.txt")
        .name(fref(31, 1), 0, "Link.txt")
        .build();
    let r = FileRecord::parse(&mut disk, ParseOptions::default()).unwrap();
    let listed: Vec<(u64, String)> = r
        .listed_names()
        .map(|n| (n.parent.record, String::from_utf16(&n.name).unwrap()))
        .collect();
    assert_eq!(
        listed,
        [
            (30, "linked file.txt".to_owned()),
            (31, "Link.txt".to_owned())
        ]
    );
}

#[test]
fn directories_and_non_resident_data() {
    let mut dir = Rec::new(30, RS)
        .dir()
        .si(0, 0)
        .name(fref(5, 5), 3, "Users")
        .build();
    let r = FileRecord::parse(&mut dir, ParseOptions::default()).unwrap();
    assert!(r.is_directory());
    assert!(r.data.is_none());

    let runs = [
        run(100, 200),
        DataRun {
            lcn: None,
            clusters: 50,
        },
        run(80, 6),
    ];
    let mut big = Rec::new(33, RS)
        .si(0, 0)
        .name(fref(30, 1), 3, "big.bin")
        .data_runs(0, 255, 1_000_000, 256 * 4096, &runs)
        .build();
    let plain = FileRecord::parse(&mut big.clone(), ParseOptions::default()).unwrap();
    assert!(plain.data_extents.is_empty());
    let with = FileRecord::parse(
        &mut big,
        ParseOptions {
            data_runs: true,
            ..ParseOptions::default()
        },
    )
    .unwrap();
    let d = with.data.unwrap();
    assert_eq!(
        (d.size, d.allocated, d.resident),
        (1_000_000, 256 * 4096, false)
    );
    assert_eq!(with.data_extents.len(), 1);
    assert_eq!(with.data_extents[0].runs, runs);
    assert_eq!(with.data_extents[0].highest_vcn, 255);
}

#[test]
fn attribute_lists_resident_and_not() {
    let entries = [
        (0x10, 0, fref(35, 3), ""),
        (0x30, 0, fref(36, 1), ""),
        (0x80, 0, fref(36, 1), ""),
        (0x80, 9, fref(37, 1), "ads"),
    ];
    let mut disk = Rec::new(35, RS).seq(3).si(0, 0).attr_list(&entries).build();
    let r = FileRecord::parse(&mut disk, ParseOptions::default()).unwrap();
    let Some(AttributeList::Resident(list)) = r.attribute_list else {
        panic!("resident list expected");
    };
    assert_eq!(list.len(), 4);
    assert_eq!(list[1].attr_type, 0x30);
    assert_eq!(list[1].record, fref(36, 1));
    assert_eq!(list[3].lowest_vcn, 9);
    assert_eq!(String::from_utf16(&list[3].name).unwrap(), "ads");
    assert_eq!(
        parse_attribute_list(&fixture::attr_list_value(&entries)).unwrap(),
        list
    );

    let mut nr = Rec::new(35, RS)
        .si(0, 0)
        .attr_list_runs(300, &[run(77, 1)])
        .build();
    let r = FileRecord::parse(&mut nr, ParseOptions::default()).unwrap();
    assert_eq!(
        r.attribute_list,
        Some(AttributeList::NonResident {
            runs: vec![run(77, 1)],
            size: 300
        })
    );
}

#[test]
fn extension_records_name_their_base() {
    let mut disk = Rec::new(36, RS)
        .base(fref(35, 3))
        .name(fref(31, 1), 1, "spill.dat")
        .build();
    let r = FileRecord::parse(&mut disk, ParseOptions::default()).unwrap();
    assert_eq!(r.base, Some(fref(35, 3)));
    assert!(r.standard.is_none());
}

#[test]
fn records_of_4096_bytes() {
    let mut disk = Rec::new(70, 4096)
        .si(0, 0)
        .name(fref(5, 5), 3, "x")
        .data(3000)
        .build();
    assert_eq!(u16::from_le_bytes([disk[6], disk[7]]), 9);
    let r = FileRecord::parse(&mut disk, ParseOptions::default()).unwrap();
    assert_eq!(r.data.unwrap().size, 3000);
}

#[test]
fn file_references_pack_and_unpack() {
    let r = FileReference::from_u64(0x0005_0000_0000_0005);
    assert_eq!(r, fref(5, 5));
    assert_eq!(r.to_u64(), 0x0005_0000_0000_0005);
    assert_eq!(FileId::from(r).ntfs(), Some(r));
    assert_eq!(FileId(1 << 70).ntfs(), None);
}

// ----- runs and boot sector ---------------------------------------------------------

#[test]
fn decodes_known_run_lists() {
    // 0x18 clusters at 0x5634, then 0x10 clusters 0x100 further, then sparse,
    // then back by 0x234.
    let bytes = [
        0x21, 0x18, 0x34, 0x56, //
        0x21, 0x10, 0x00, 0x01, //
        0x01, 0x08, //
        0x21, 0x04, 0xCC, 0xFD, //
        0x00,
    ];
    let runs = decode_runs(&bytes).unwrap();
    assert_eq!(
        runs,
        [
            run(0x5634, 0x18),
            run(0x5734, 0x10),
            DataRun {
                lcn: None,
                clusters: 8
            },
            run(0x5734 - 0x234, 4),
        ]
    );
    assert_eq!(decode_runs(&encode_runs(&runs)).unwrap(), runs);
}

#[test]
fn refuses_bad_run_lists() {
    for bad in [
        &[0x09u8, 1, 1, 1, 1, 1, 1, 1, 1, 1][..], // length size 9
        &[0x11, 0x00, 0x05],                      // zero length
        &[0x11, 0x05, 0xF0],                      // starts before cluster 0
        &[0x21, 0x05, 0x01],                      // truncated offset
        &[0x10, 0x05],                            // length size 0
    ] {
        assert!(decode_runs(bad).is_err(), "{bad:?}");
    }
    assert_eq!(decode_runs(&[]).unwrap(), []);
}

#[test]
fn parses_the_boot_sector() {
    let b = fixture::boot_sector(4096, 1000, 10, 1024);
    let boot = BootSector::parse(&b).unwrap();
    assert_eq!(boot.bytes_per_sector, 512);
    assert_eq!(boot.cluster_size, 4096);
    assert_eq!(boot.mft_lcn, 10);
    assert_eq!(boot.record_size, 1024);
    assert_eq!(boot.index_record_size, 4096);
    assert_eq!(boot.volume_bytes(), 1000 * 4096);

    let mut fat = b.clone();
    fat[3..11].copy_from_slice(b"MSDOS5.0");
    assert_eq!(BootSector::parse(&fat), Err(ParseError::NotNtfs));
    let mut big_clusters = b.clone();
    big_clusters[0x0D] = 0xF4; // 2^12 sectors of 512 bytes: 2 MiB
    big_clusters[0x30] = 1;
    assert_eq!(
        BootSector::parse(&big_clusters).unwrap().cluster_size,
        1 << 21
    );
    for (at, v) in [(0x0D, 3u8), (0x0D, 0), (0x40, 0x80), (0x40, 0xEF), (510, 0)] {
        let mut bad = b.clone();
        bad[at] = v;
        assert!(BootSector::parse(&bad).is_err(), "byte {at:#x} = {v:#x}");
    }
    let mut far = b;
    far[0x30..0x38].copy_from_slice(&5000u64.to_le_bytes());
    assert!(BootSector::parse(&far).is_err(), "MFT past the volume end");
}

// ----- USN records --------------------------------------------------------------------

#[test]
fn parses_usn_records_of_each_version() {
    let mut buf = 0x4000u64.to_le_bytes().to_vec();
    let file = fref(34, 2).to_u64();
    buf.extend(fixture::usn_v2(
        file,
        0x0001_0000_0000_001E,
        0x1000,
        0x8000_0100,
        0x20,
        "new.txt",
    ));
    buf.extend(fixture::usn_v3(
        7 | (9 << 64),
        5,
        0x1100,
        0x0000_2000,
        "renamed ü",
    ));
    buf.extend(fixture::usn_v4(7, 0x1200, 0x2, &[(0, 4096), (65536, 100)]));
    let b = UsnBuffer::parse(&buf).unwrap();
    assert_eq!(b.next, 0x4000);
    let records: Vec<UsnRecord> = b.records().map(Result::unwrap).collect();
    assert_eq!(records.len(), 3);

    let UsnRecord::Change(v2) = &records[0] else {
        panic!("V2 expected")
    };
    assert_eq!(v2.version, 2);
    assert_eq!(v2.file.ntfs(), Some(fref(34, 2)));
    assert_eq!(v2.parent.ntfs(), Some(fref(30, 1)));
    assert_eq!(v2.usn, 0x1000);
    assert_eq!(v2.timestamp, ft(7));
    assert_eq!(v2.reason, Reason::FILE_CREATE | Reason::CLOSE);
    assert_eq!(v2.attributes, 0x20);
    assert_eq!(v2.security_id, 0x105);
    assert_eq!(String::from_utf16(&v2.name).unwrap(), "new.txt");

    let UsnRecord::Change(v3) = &records[1] else {
        panic!("V3 expected")
    };
    assert_eq!(v3.version, 3);
    assert_eq!(v3.file, FileId(7 | (9 << 64)));
    assert_eq!(v3.file.ntfs(), None);
    assert!(v3.reason.contains(Reason::RENAME_NEW_NAME));
    assert_eq!(String::from_utf16(&v3.name).unwrap(), "renamed ü");

    let UsnRecord::Ranges(v4) = &records[2] else {
        panic!("V4 expected")
    };
    assert_eq!(v4.usn, 0x1200);
    assert_eq!(v4.extents.len(), 2);
    assert_eq!((v4.extents[1].offset, v4.extents[1].length), (65536, 100));
    assert_eq!(records[2].usn(), 0x1200);
}

#[test]
fn bad_usn_records_end_the_iteration() {
    let good = fixture::usn_v2(40, 5, 1, 0x100, 0, "a");
    let mut zero_len = good.clone();
    zero_len[..4].copy_from_slice(&0u32.to_le_bytes());
    let mut too_long = good.clone();
    too_long[..4].copy_from_slice(&4096u32.to_le_bytes());
    let mut version = good.clone();
    version[4] = 9;
    let mut name = good.clone();
    name[0x3A] = 0xF0; // name offset past the record
    for bad in [zero_len, too_long, version, name] {
        assert!(parse_record(&bad).is_err());
        let mut buf = 0u64.to_le_bytes().to_vec();
        buf.extend(&good);
        buf.extend(&bad);
        let all: Vec<_> = UsnBuffer::parse(&buf).unwrap().records().collect();
        assert_eq!(all.len(), 2);
        assert!(all[0].is_ok() && all[1].is_err());
    }
    assert!(UsnBuffer::parse(&[1, 2, 3]).is_err());
}

#[test]
fn reasons_name_themselves() {
    let r = Reason::FILE_CREATE | Reason::CLOSE;
    assert_eq!(format!("{r:?}"), "FILE_CREATE|CLOSE");
    assert_eq!(format!("{:?}", Reason(0x0800_0000)), "0x8000000");
    assert_eq!(format!("{:?}", Reason(0)), "0x0");
    assert!(r.affects_index());
    assert!(Reason::RENAME_OLD_NAME.affects_index());
    assert!(Reason::DATA_EXTEND.affects_index());
    assert!(!(Reason::SECURITY_CHANGE | Reason::CLOSE).affects_index());
    assert!(!Reason::OBJECT_ID_CHANGE.affects_index());
    assert!(r.intersects(Reason::CLOSE) && !r.contains(Reason::FILE_DELETE));
}

// ----- whole volumes ------------------------------------------------------------------

/// The test volume's records besides `$MFT` (and its extension record 15).
fn test_records(rs: usize) -> Vec<(u32, Vec<u8>)> {
    let root = fref(5, 5);
    let users = fref(30, 1);
    let program_files = fref(31, 1);
    let mut torn = Rec::new(39, rs).si(0, 0).name(root, 3, "torn.txt").build();
    torn[rs - 1] ^= 0x55;
    let mut baad = Rec::new(38, rs).si(0, 0).name(root, 3, "baad.txt").build();
    baad[..4].copy_from_slice(b"BAAD");
    vec![
        (
            5,
            Rec::new(5, rs)
                .seq(5)
                .dir()
                .si(0, 0x06)
                .name(root, 3, ".")
                .build(),
        ),
        (
            11,
            Rec::new(11, rs)
                .seq(11)
                .dir()
                .si(0, 0x06)
                .name(root, 3, "$Extend")
                .build(),
        ),
        (
            24,
            Rec::new(24, rs)
                .dir()
                .si(0, 0x06)
                .name(fref(11, 11), 3, "$RmMetadata")
                .build(),
        ),
        (
            25,
            Rec::new(25, rs)
                .si(0, 0x06)
                .name(fref(24, 1), 3, "$Repair")
                .build(),
        ),
        (
            26,
            Rec::new(26, rs)
                .si(0, 0x06)
                .name(fref(11, 11), 3, "$UsnJrnl")
                .build(),
        ),
        (
            30,
            Rec::new(30, rs)
                .dir()
                .si(1, 0)
                .name(root, 3, "Users")
                .build(),
        ),
        (
            31,
            Rec::new(31, rs)
                .dir()
                .si(2, 0x1)
                .name(root, 1, "Program Files")
                .name(root, 2, "PROGRA~1")
                .build(),
        ),
        (
            32,
            Rec::new(32, rs)
                .seq(4)
                .si(3, 0x20)
                .name(root, 3, "readme.txt")
                .data(100)
                .stream("Zone.Identifier", 26)
                .build(),
        ),
        (
            33,
            Rec::new(33, rs)
                .si(4, 0x20)
                .name(users, 3, "big.bin")
                .data_runs(0, 244, 1_000_000, 245 * 4096, &[run(1000, 245)])
                .build(),
        ),
        (
            34,
            Rec::new(34, rs)
                .si(5, 0x20)
                .name(users, 1, "linked file.txt")
                .name(users, 2, "LINKED~1.TXT")
                .name(program_files, 0, "Link.txt")
                .data(42)
                .build(),
        ),
        (
            35,
            Rec::new(35, rs)
                .seq(3)
                .si(6, 0x20)
                .attr_list(&[
                    (0x10, 0, fref(35, 3), ""),
                    (0x30, 0, fref(36, 1), ""),
                    (0x80, 0, fref(36, 1), ""),
                ])
                .build(),
        ),
        (
            36,
            Rec::new(36, rs)
                .base(fref(35, 3))
                .name(program_files, 1, "spill.dat")
                .data_runs(0, 1, 5000, 8192, &[run(900, 2)])
                .build(),
        ),
        (
            37,
            Rec::new(37, rs)
                .unused()
                .si(0, 0)
                .name(root, 3, "deleted.txt")
                .build(),
        ),
        (38, baad),
        (39, torn),
        (
            40,
            Rec::new(40, rs)
                .si(0, 0)
                .name(fref(50, 1), 3, "lost.txt")
                .build(),
        ),
        (
            41,
            Rec::new(41, rs)
                .dir()
                .si(7, 0x2)
                .name(users, 3, "Deep")
                .build(),
        ),
        (
            42,
            Rec::new(42, rs)
                .seq(9)
                .si(8, 0)
                .name(fref(41, 1), 3, "deeper.md")
                .build(),
        ),
        (
            43,
            Rec::new(43, rs)
                .base(fref(30, 9))
                .name(users, 3, "stray.txt")
                .build(),
        ),
        (45, Rec::new(45, rs).si(0, 0).data(5).build()),
    ]
}

/// (path, folder, size, secondary hard link, MFT sequence)
type Row = (String, bool, u64, bool, u16);

fn rows(store: &Store) -> BTreeMap<String, Row> {
    store
        .iter()
        .map(|id| {
            let path = store.full_path(id);
            let row = (
                path.clone(),
                store.is_folder(id),
                store.size(id).unwrap(),
                store.is_hard_link_secondary(id),
                store.mft_sequence(id).unwrap(),
            );
            (path, row)
        })
        .collect()
}

fn expected_rows() -> BTreeMap<String, Row> {
    [
        ("C:", true, 1_005_184, false, 5),
        ("C:\\Users", true, 1_000_042, false, 1),
        ("C:\\Program Files", true, 5042, false, 1),
        ("C:\\readme.txt", false, 100, false, 4),
        ("C:\\Users\\big.bin", false, 1_000_000, false, 1),
        ("C:\\Users\\linked file.txt", false, 42, false, 1),
        ("C:\\Program Files\\Link.txt", false, 42, true, 1),
        ("C:\\Program Files\\spill.dat", false, 5000, false, 3),
        ("C:\\Users\\Deep", true, 0, false, 1),
        ("C:\\Users\\Deep\\deeper.md", false, 0, false, 9),
    ]
    .into_iter()
    .map(|(p, f, s, h, q)| (p.to_owned(), (p.to_owned(), f, s, h, q)))
    .collect()
}

fn expected_report(records: u64, mft_extension: bool) -> ScanReport {
    let ext = u64::from(mft_extension);
    ScanReport {
        records,
        in_use: 18 + ext,
        extension_records: 2 + ext,
        bad_records: 2,
        hard_link_names: 1,
        // $MFT, $Extend, $RmMetadata and $UsnJrnl ($Repair goes with its
        // folder).
        system_skipped: 4,
        nameless: 1,
        stray_extensions: 1,
        orphans: vec![40],
        ..ScanReport::default()
    }
}

/// A 4 KiB-cluster volume whose MFT is in three fragments, the last two
/// listed in an extension record of `$MFT`.
fn fragmented() -> Layout {
    Layout {
        cluster: 4096,
        record_size: RS,
        runs: vec![(10, 4), (40, 6), (20, 6)],
        split_at: Some(1),
        total_clusters: 64,
    }
}

/// A 512-byte-cluster volume: every record spans two clusters, and runs of
/// odd length split records between fragments.
fn small_clusters() -> Layout {
    Layout {
        cluster: 512,
        record_size: RS,
        runs: vec![(20, 3), (100, 5), (300, 120)],
        split_at: None,
        total_clusters: 512,
    }
}

fn scan_image(image: &[u8], chunk_bytes: usize) -> super::volume::NtfsScan {
    let volume = MftVolume::open(image).unwrap();
    let options = ScanOptions {
        chunk_bytes,
        columns: ColumnConfig::ALL,
        ..ScanOptions::drive('c')
    };
    volume
        .scan(&options, &ScanProgress::default(), &AtomicBool::new(false))
        .unwrap()
}

fn check_scan(scan: &super::volume::NtfsScan, records: u64, mft_extension: bool) {
    assert_eq!(rows(&scan.store), expected_rows());
    let mut report = scan.report.clone();
    let want = expected_report(records, mft_extension);
    assert_eq!(report.build.orphans.len(), 3, "{:?}", report.build);
    assert_eq!(report.build.dropped, 4);
    report.build = want.build.clone();
    report.bytes_read = 0;
    report.read_time = want.read_time;
    assert_eq!(report, want);
}

#[test]
fn scans_a_fragmented_mft_with_an_attribute_list() {
    let layout = fragmented();
    let image = fixture::volume(&layout, &test_records(RS));
    let volume = MftVolume::open(&image[..]).unwrap();
    assert_eq!(volume.record_count(), 64);
    assert_eq!(volume.mft_runs(), [run(10, 4), run(40, 6), run(20, 6)]);
    for chunk in [1, 4096, 5000, 8 << 20] {
        let scan = scan_image(&image, chunk);
        check_scan(&scan, 64, true);
        assert_eq!(scan.report.bytes_read, 64 * RS as u64);
    }
}

#[test]
fn scans_records_split_across_fragments() {
    let image = fixture::volume(&small_clusters(), &test_records(RS));
    let volume = MftVolume::open(&image[..]).unwrap();
    assert_eq!(volume.record_count(), 64);
    let raw = volume.read_record(1).unwrap();
    assert_eq!(raw.len(), RS);
    for chunk in [1, 1536, 3 << 10, 1 << 20] {
        check_scan(&scan_image(&image, chunk), 64, false);
    }
}

#[test]
fn the_store_has_the_crawlers_shape() {
    let scan = scan_image(&fixture::volume(&fragmented(), &test_records(RS)), 1 << 20);
    let s = &scan.store;
    let root = EntryId::new(0);
    assert!(s.is_root(root));
    assert_eq!(s.name(root).to_string_lossy(), "C:");
    assert!(s.parent_order_intact() && s.name_order_intact());
    let find = |p: &str| s.iter().find(|&id| s.full_path(id) == p).unwrap();
    let readme = find("C:\\readme.txt");
    let m = s.meta(readme);
    assert_eq!(
        (
            m.date_created,
            m.date_modified,
            m.date_accessed,
            m.attributes
        ),
        (ft(3), ft(4), ft(5), 0x20)
    );
    assert_eq!(s.attributes(find("C:\\Program Files")), Some(0x11));
    assert_eq!(s.attributes(root), Some(0x16));
    assert_eq!(
        s.date_modified(find("C:\\Users\\Deep\\deeper.md")),
        Some(ft(9))
    );
}

#[test]
fn ntfs_columns_survive_snapshots_and_compaction() {
    let mut store = scan_image(&fixture::volume(&fragmented(), &test_records(RS)), 1 << 20).store;
    let dir = std::env::temp_dir().join(format!("gf-ntfs-snap-{}", std::process::id()));
    let path = dir.join(snapshot::FILE_NAME);
    snapshot::save(&path, &store, None, &[]).unwrap();
    let loaded = snapshot::load(&path).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(loaded.store, store);
    assert_eq!(rows(&loaded.store), expected_rows());

    let users = store
        .iter()
        .find(|&id| store.full_path(id) == "C:\\Users")
        .unwrap();
    let readme = store
        .iter()
        .find(|&id| store.full_path(id) == "C:\\readme.txt")
        .unwrap();
    let name = NameBuf::new("new.txt").unwrap();
    let meta = Meta {
        size: 0,
        ..Meta::UNKNOWN
    };
    let added = store
        .insert(users, name.as_name(), Kind::File, &meta)
        .unwrap();
    assert_eq!(store.mft_sequence(added), Some(0));
    assert_eq!(store.mft_record(added), Some(0));
    assert_eq!(store.mft_record(readme), Some(32));
    store.set_mft_sequence(added, 77).unwrap();
    store.set_mft_record(added, 60).unwrap();
    store.delete(readme).unwrap();
    let records_before: BTreeMap<String, u32> = store
        .iter()
        .map(|id| (store.full_path(id), store.mft_record(id).unwrap()))
        .collect();
    store.compact();
    let records_after: BTreeMap<String, u32> = store
        .iter()
        .map(|id| (store.full_path(id), store.mft_record(id).unwrap()))
        .collect();
    assert_eq!(records_after, records_before);
    assert_eq!(records_after[r"C:\Users\new.txt"], 60);
    assert_eq!(records_after["C:"], 5);
    assert_eq!(store.mft_record_column().unwrap().len(), store.len());
    let mut want = expected_rows();
    want.remove("C:\\readme.txt");
    let root = want.get_mut("C:").unwrap();
    root.2 -= 100;
    want.insert(
        "C:\\Users\\new.txt".into(),
        ("C:\\Users\\new.txt".into(), false, 0, false, 77),
    );
    assert_eq!(rows(&store), want);
}

#[test]
fn crawled_stores_have_no_mft_column() {
    let store = Store::default();
    assert_eq!(store.mft_sequence_column(), None);
    assert_eq!(store.heap_bytes().mft_sequence, 0);
    assert_eq!(store.mft_record_column(), None);
    assert_eq!(store.heap_bytes().mft_record, 0);
    assert_eq!(VolumeMap::from_store(&store, &[]), None);
}

/// Checks that two maps name the same paths for every record.
fn same_maps(a: (&Store, &VolumeMap), b: (&Store, &VolumeMap)) {
    assert_eq!(a.1.records(a.0), b.1.records(b.0));
    for r in a.1.records(a.0) {
        let paths = |(s, m): (&Store, &VolumeMap)| -> Vec<String> {
            let mut p: Vec<String> = m
                .entries(s, r)
                .into_iter()
                .map(|id| s.full_path(id))
                .collect();
            // Further hard-link names may come in another order.
            p[1..].sort();
            p
        };
        assert_eq!(paths(a), paths(b), "record {r}");
    }
}

fn root_named(store: &Store, name: &str) -> EntryId {
    store
        .roots()
        .find(|&r| store.name(r).to_string_lossy() == name)
        .unwrap()
}

#[test]
fn maps_rebuilt_from_the_store_match_the_scans() {
    let scan = scan_image(&fixture::volume(&fragmented(), &test_records(RS)), 1 << 20);
    let rebuilt = VolumeMap::from_store(&scan.store, &[root_named(&scan.store, "C:")]).unwrap();
    assert_eq!(rebuilt.len(), 1);
    same_maps((&scan.store, &scan.map), (&scan.store, &rebuilt[0]));
    assert_eq!(rebuilt[0].entry(&scan.store, 40), None, "orphan");
    assert_eq!(rebuilt[0].entry(&scan.store, 26), None, "below $Extend");
    // No roots, no maps; a root that is not given leaves its entries out.
    assert_eq!(VolumeMap::from_store(&scan.store, &[]), Some(Vec::new()));
}

#[test]
fn bad_volumes_are_errors() {
    let layout = fragmented();
    let image = fixture::volume(&layout, &test_records(RS));
    let mft0 = 10 * 4096;

    let mut not_ntfs = image.clone();
    not_ntfs[3..11].copy_from_slice(b"EXFAT   ");
    assert!(matches!(
        MftVolume::open(&not_ntfs[..]),
        Err(super::volume::ScanError::Parse(ParseError::NotNtfs))
    ));
    let mut no_mft = image.clone();
    no_mft[mft0..mft0 + RS].fill(0);
    assert!(MftVolume::open(&no_mft[..]).is_err());
    let mut lost_extension = image.clone();
    let rec15 = mft0 + 15 * RS;
    lost_extension[rec15..rec15 + RS].fill(0);
    assert!(MftVolume::open(&lost_extension[..]).is_err());
    assert!(MftVolume::open(&image[..4000]).is_err());

    let volume = MftVolume::open(&image[..]).unwrap();
    assert!(volume.read_record(64).is_err());
    let cancelled = volume.scan(
        &ScanOptions::drive('c'),
        &ScanProgress::default(),
        &AtomicBool::new(true),
    );
    assert!(matches!(
        cancelled,
        Err(super::volume::ScanError::Cancelled)
    ));
    let truncated = &image[..30 * 4096];
    let err = MftVolume::open(truncated).unwrap().scan(
        &ScanOptions::drive('c'),
        &ScanProgress::default(),
        &AtomicBool::new(false),
    );
    assert!(matches!(err, Err(super::volume::ScanError::Io(_))));
}

// ----- single records and live changes (M1.6) -------------------------------------------

/// `base` with some records replaced (or added); an empty vector makes the
/// record unused.
fn replace(base: Vec<(u32, Vec<u8>)>, with: Vec<(u32, Vec<u8>)>) -> Vec<(u32, Vec<u8>)> {
    let mut out: Vec<(u32, Vec<u8>)> = base
        .into_iter()
        .filter(|(n, _)| !with.iter().any(|(m, _)| m == n))
        .collect();
    out.extend(with.into_iter().filter(|(_, b)| !b.is_empty()));
    out
}

/// The test volume after a round of changes: a rename with a new hard link,
/// a move, a hard link removed, a folder and its file deleted, the file's
/// record reused, new files and changed attributes.
fn changed_records() -> Vec<(u32, Vec<u8>)> {
    let root = fref(5, 5);
    let users = fref(30, 1);
    let pf = fref(31, 1);
    replace(
        test_records(RS),
        vec![
            (
                30,
                Rec::new(30, RS)
                    .dir()
                    .si(1, 0x2)
                    .name(root, 3, "Users")
                    .build(),
            ),
            (
                32,
                Rec::new(32, RS)
                    .seq(4)
                    .si(3, 0x20)
                    .name(root, 3, "README.md")
                    .name(users, 0, "readme-link")
                    .data(100)
                    .build(),
            ),
            (
                33,
                Rec::new(33, RS)
                    .si(4, 0x20)
                    .name(pf, 3, "big.bin")
                    .data_runs(0, 244, 1_000_000, 245 * 4096, &[run(1000, 245)])
                    .build(),
            ),
            (
                34,
                Rec::new(34, RS)
                    .si(5, 0x20)
                    .name(users, 1, "linked file.txt")
                    .name(users, 2, "LINKED~1.TXT")
                    .data(42)
                    .build(),
            ),
            (41, Vec::new()),
            (
                42,
                Rec::new(42, RS)
                    .seq(10)
                    .si(9, 0)
                    .name(users, 3, "fresh.txt")
                    .data(3)
                    .build(),
            ),
            (
                45,
                Rec::new(45, RS)
                    .si(0, 0)
                    .name(root, 3, "was-nameless.txt")
                    .data(5)
                    .build(),
            ),
            (
                50,
                Rec::new(50, RS)
                    .si(10, 0x20)
                    .name(users, 3, "new.log")
                    .data(7)
                    .build(),
            ),
        ],
    )
}

#[test]
fn reads_single_record_states() {
    let image = fixture::volume(&fragmented(), &test_records(RS));
    let v = MftVolume::open(&image[..]).unwrap();
    let names = |s: &RecordState| -> Vec<(u64, String)> {
        s.names
            .iter()
            .map(|n| {
                (
                    n.parent.record,
                    n.name.as_name().to_string_lossy().into_owned(),
                )
            })
            .collect()
    };
    let linked = v.read_state(34).unwrap().unwrap();
    assert_eq!(
        names(&linked),
        [
            (30, "linked file.txt".to_owned()),
            (31, "Link.txt".to_owned())
        ]
    );
    assert_eq!(
        (linked.meta.size, linked.folder, linked.sequence),
        (42, false, 1)
    );
    // Attributes in an extension record are merged in.
    let spill = v.read_state(35).unwrap().unwrap();
    assert_eq!(names(&spill), [(31, "spill.dat".to_owned())]);
    assert_eq!((spill.meta.size, spill.sequence), (5000, 3));
    let users = v.read_state(30).unwrap().unwrap();
    assert!(users.folder);
    assert_eq!(users.meta.size, 0);
    for nothing in [11, 36, 37, 44] {
        assert_eq!(v.read_state(nothing).unwrap(), None, "record {nothing}");
    }
    assert!(v.read_state(39).is_err(), "torn record");
    assert!(v.read_state(64).is_err(), "past the MFT");
    // `scan_records` hands out the same states.
    let mut all = Vec::new();
    v.scan_records(
        4096,
        &ScanProgress::default(),
        &AtomicBool::new(false),
        &mut |s| {
            all.push(s);
        },
    )
    .unwrap();
    assert!(all.contains(&linked) && all.contains(&spill) && all.contains(&users));
    assert_eq!(all.len(), 14, "root and 13 user records with a base record");
}

#[test]
fn the_volume_map_finds_every_name() {
    let scan = scan_image(&fixture::volume(&fragmented(), &test_records(RS)), 1 << 20);
    let (s, map) = (&scan.store, &scan.map);
    let path = |id: EntryId| s.full_path(id);
    assert_eq!(path(map.entry(s, ROOT_RECORD).unwrap()), "C:");
    assert_eq!(path(map.entry(s, 30).unwrap()), "C:\\Users");
    let linked: Vec<String> = map.entries(s, 34).into_iter().map(path).collect();
    assert_eq!(
        linked,
        ["C:\\Users\\linked file.txt", "C:\\Program Files\\Link.txt"]
    );
    assert_eq!(map.entry(s, 40), None, "orphan");
    assert_eq!(map.entry(s, 26), None, "below $Extend");
    assert_eq!(map.entry(s, 1 << 40), None);
    assert!(map.heap_bytes() >= 4 * 43);
}

#[test]
fn one_store_holds_several_volumes() {
    let c = fixture::volume(&fragmented(), &test_records(RS));
    let d = fixture::volume(&small_clusters(), &changed_records());
    let mut b = NtfsBuilder::new(ColumnConfig::DEFAULT, 64);
    let mut states = Vec::new();
    for (name, image) in [("C:", &c), ("D:", &d)] {
        let volume = b.add_volume(name);
        let v = MftVolume::open(&image[..]).unwrap();
        v.scan_records(
            4096,
            &ScanProgress::default(),
            &AtomicBool::new(false),
            &mut |s| {
                states.push((volume, s));
            },
        )
        .unwrap();
    }
    // Volumes interleaved, records in any order.
    states.reverse();
    for (volume, s) in &states {
        b.add(*volume, s);
    }
    let mut built = b.finish();
    let alone = |image: &[u8]| rows(&scan_image(image, 1 << 20).store);
    let mut want = alone(&c);
    want.extend(alone(&d).into_iter().map(|(p, mut v)| {
        v.0 = v.0.replacen("C:", "D:", 1);
        (p.replacen("C:", "D:", 1), v)
    }));
    assert_eq!(rows(&built.store), want);
    let path = |s: &Store, ids: Vec<EntryId>| -> Vec<String> {
        ids.into_iter().map(|id| s.full_path(id)).collect()
    };
    assert_eq!(
        path(&built.store, built.maps[0].entries(&built.store, 32)),
        [r"C:\readme.txt"]
    );
    assert_eq!(
        path(&built.store, built.maps[1].entries(&built.store, 32)),
        [r"D:\README.md", r"D:\Users\readme-link"]
    );
    // A change on D: leaves C: alone.
    let mut stats = ApplyStats::default();
    let gone = RecordChange::Remove(FileReference {
        record: 32,
        sequence: 4,
    });
    built.maps[1].apply(&mut built.store, &gone, &mut stats);
    assert_eq!(stats.deleted, 2);
    assert_eq!(built.maps[0].entries(&built.store, 32).len(), 1);
    assert!(built.maps[1].entries(&built.store, 32).is_empty());

    // The maps come back from the store alone, volumes matched by root name.
    let roots = [
        root_named(&built.store, "C:"),
        root_named(&built.store, "D:"),
    ];
    let rebuilt = VolumeMap::from_store(&built.store, &roots).unwrap();
    same_maps((&built.store, &built.maps[0]), (&built.store, &rebuilt[0]));
    same_maps((&built.store, &built.maps[1]), (&built.store, &rebuilt[1]));
    let only_d = VolumeMap::from_store(&built.store, &roots[1..]).unwrap();
    same_maps((&built.store, &built.maps[1]), (&built.store, &only_d[0]));
}

#[test]
fn applied_changes_match_a_fresh_scan() {
    let before = fixture::volume(&fragmented(), &test_records(RS));
    let after = fixture::volume(&fragmented(), &changed_records());
    let mut scan = scan_image(&before, 1 << 20);
    let v = MftVolume::open(&after[..]).unwrap();
    let state = |r: u64| RecordChange::Upsert(v.read_state(r).unwrap().unwrap());
    let changes = [
        state(32),
        state(33),
        RecordChange::Remove(fref(42, 9)),
        RecordChange::Remove(fref(41, 1)),
        state(42),
        state(50),
        state(34),
        state(45),
        state(30),
        // Stale: the index holds record 33 under sequence 1.
        RecordChange::Remove(fref(33, 7)),
        // System records never become entries.
        RecordChange::Upsert(RecordState {
            record: 11,
            sequence: 11,
            folder: true,
            meta: Meta::UNKNOWN,
            names: Vec::new(),
        }),
    ];
    let mut stats = ApplyStats::default();
    for c in &changes {
        scan.map.apply(&mut scan.store, c, &mut stats);
    }
    assert_eq!(
        stats,
        ApplyStats {
            inserted: 4,
            renamed: 1,
            moved: 1,
            updated: 1,
            deleted: 3,
            unresolved: 0,
            ignored: 2,
        }
    );
    let fresh = scan_image(&after, 1 << 20);
    assert_eq!(rows(&scan.store), rows(&fresh.store));
    let meta = |s: &Store| -> BTreeMap<String, Meta> {
        s.iter().map(|id| (s.full_path(id), s.meta(id))).collect()
    };
    assert_eq!(meta(&scan.store), meta(&fresh.store));
    assert_eq!(scan.map.entries(&scan.store, 32).len(), 2);
    assert!(
        scan.store
            .is_hard_link_secondary(scan.map.entries(&scan.store, 32)[1])
    );

    // A compaction keeps the map in step.
    let ids = scan.store.compact();
    scan.map.remap(&ids);
    assert_eq!(rows(&scan.store), rows(&fresh.store));
    for r in [5, 30, 32, 33, 34, 42, 45, 50] {
        let got: Vec<String> = scan
            .map
            .entries(&scan.store, r)
            .into_iter()
            .map(|id| scan.store.full_path(id))
            .collect();
        let want: Vec<String> = fresh
            .map
            .entries(&fresh.store, r)
            .into_iter()
            .map(|id| fresh.store.full_path(id))
            .collect();
        assert_eq!(got, want, "record {r}");
    }
    assert_eq!(scan.map.entry(&scan.store, 41), None);

    // Through a snapshot: the record column rebuilds the map, and changes
    // apply to the loaded store as they did to the original.
    let dir = std::env::temp_dir().join(format!("gf-ntfs-replay-{}", std::process::id()));
    let path = dir.join(snapshot::FILE_NAME);
    let mut before_scan = scan_image(&before, 1 << 20);
    snapshot::save(&path, &before_scan.store, None, &[]).unwrap();
    let mut loaded = snapshot::load(&path).unwrap().store;
    let _ = std::fs::remove_dir_all(&dir);
    let mut maps = VolumeMap::from_store(&loaded, &[root_named(&loaded, "C:")]).unwrap();
    same_maps((&before_scan.store, &before_scan.map), (&loaded, &maps[0]));
    let mut stats = ApplyStats::default();
    for c in &changes {
        maps[0].apply(&mut loaded, c, &mut stats);
        before_scan
            .map
            .apply(&mut before_scan.store, c, &mut ApplyStats::default());
    }
    assert_eq!(rows(&loaded), rows(&fresh.store));
    assert_eq!(meta(&loaded), meta(&fresh.store));
    same_maps((&loaded, &maps[0]), (&fresh.store, &fresh.map));
    // Inserted entries carry their record number, so a second round trip
    // (after a compaction) still rebuilds the same map.
    let ids = loaded.compact();
    maps[0].remap(&ids);
    let again = VolumeMap::from_store(&loaded, &[root_named(&loaded, "C:")]).unwrap();
    same_maps((&loaded, &maps[0]), (&loaded, &again[0]));
    same_maps((&loaded, &again[0]), (&fresh.store, &fresh.map));
}

// ----- random input never panics ------------------------------------------------------

fn fragmented_image() -> &'static [u8] {
    static IMAGE: OnceLock<Vec<u8>> = OnceLock::new();
    IMAGE.get_or_init(|| fixture::volume(&fragmented(), &test_records(RS)))
}

/// Byte ranges of the fragmented image worth corrupting: the boot sector and
/// the MFT's three fragments.
const REGIONS: [(usize, usize); 4] = [
    (0, 512),
    (10 * 4096, 4 * 4096),
    (40 * 4096, 6 * 4096),
    (20 * 4096, 6 * 4096),
];

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn random_bytes_never_panic(mut bytes in proptest::collection::vec(any::<u8>(), 0..1500)) {
        let _ = decode_runs(&bytes);
        let _ = BootSector::parse(&bytes);
        let _ = parse_record(&bytes);
        let _ = parse_attribute_list(&bytes);
        if let Ok(b) = UsnBuffer::parse(&bytes) {
            let _ = b.records().count();
        }
        let _ = FileRecord::parse(&mut bytes.clone(), ParseOptions { data_runs: true, ..ParseOptions::default() });
        if bytes.len() >= 4 {
            bytes[..4].copy_from_slice(b"FILE");
        }
        let _ = FileRecord::parse(&mut bytes, ParseOptions { data_runs: true, ..ParseOptions::default() });
    }

    #[test]
    fn corrupted_records_never_panic(
        which in 0usize..20,
        edits in proptest::collection::vec((0usize..RS, any::<u8>()), 1..12),
        reprotect in any::<bool>(),
    ) {
        let records = test_records(RS);
        let (_, bytes) = &records[which % records.len()];
        let mut b = bytes.clone();
        if reprotect {
            // Corrupt the fixed-up record and protect it again, so the
            // fixups pass and the attribute parsing sees the damage.
            apply_fixups(&mut b).ok();
            for &(at, v) in &edits {
                if !(4..8).contains(&at) {
                    b[at] = v;
                }
            }
            fixture::protect(&mut b, 0x0102);
        } else {
            for &(at, v) in &edits {
                b[at] = v;
            }
        }
        let _ = FileRecord::parse(&mut b, ParseOptions { data_runs: true, ..ParseOptions::default() });
    }

    #[test]
    fn corrupted_usn_buffers_never_panic(
        edits in proptest::collection::vec((0usize..400, any::<u8>()), 1..8),
    ) {
        let mut buf = 9u64.to_le_bytes().to_vec();
        buf.extend(fixture::usn_v2(40, 5, 1, 0x100, 0, "a name"));
        buf.extend(fixture::usn_v3(7, 5, 2, 0x200, "other"));
        buf.extend(fixture::usn_v4(7, 3, 0x2, &[(0, 1), (2, 3)]));
        let n = buf.len();
        for (at, v) in edits {
            buf[at % n] = v;
        }
        let _ = UsnBuffer::parse(&buf).map(|b| b.records().count());
    }

    #[test]
    fn run_lists_round_trip(
        runs in proptest::collection::vec((any::<bool>(), 1u64..1 << 40, 0u64..1 << 40), 0..20),
    ) {
        let runs: Vec<DataRun> = runs
            .into_iter()
            .map(|(sparse, clusters, lcn)| DataRun {
                lcn: (!sparse).then_some(lcn),
                clusters,
            })
            .collect();
        prop_assert_eq!(decode_runs(&encode_runs(&runs)).unwrap(), runs);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(160))]

    #[test]
    fn corrupted_volumes_never_panic(
        edits in proptest::collection::vec((0usize..4, 0usize..1 << 16, any::<u8>()), 1..16),
    ) {
        let mut image = fragmented_image().to_vec();
        for (region, at, v) in edits {
            let (start, len) = REGIONS[region];
            image[start + at % len] = v;
        }
        if let Ok(volume) = MftVolume::open(&image[..]) {
            let options = ScanOptions { chunk_bytes: 4096, ..ScanOptions::drive('c') };
            let _ = volume.scan(&options, &ScanProgress::default(), &AtomicBool::new(false));
        }
    }
}
