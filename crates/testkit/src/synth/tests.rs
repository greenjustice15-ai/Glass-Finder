use super::*;
use std::collections::HashSet;

/// Pinned FNV-1a 64 hashes of the EFU output. A change here must come with a
/// `GENERATOR_VERSION` bump and a note in docs/PROGRESS.md: M3.2's golden
/// files are made from these exact trees.
const SMALL_EFU_HASH: u64 = 0x742f_fc5a_2728_b181;
const ONE_MILLION_EFU_HASH: u64 = 0xc96b_e2de_adcf_eebe;

#[test]
fn same_spec_same_tree() {
    let a = SynthSpec::SMALL.generate().unwrap();
    let b = SynthSpec::SMALL.generate().unwrap();
    assert_eq!(a, b);
    let other = SynthSpec {
        seed: 1,
        ..SynthSpec::SMALL
    }
    .generate()
    .unwrap();
    assert_ne!(a, other);
    assert_eq!(a.len(), 2_000);
}

#[test]
fn spec_is_checked() {
    assert_eq!(
        SynthSpec {
            version: 99,
            ..SynthSpec::SMALL
        }
        .generate(),
        Err(SynthError::UnsupportedVersion(99))
    );
    assert_eq!(
        SynthSpec::new(0).generate(),
        Err(SynthError::BadEntryCount(0))
    );
    let tiny = SynthSpec::new(1).generate().unwrap();
    assert_eq!(tiny.full_path(0), "C:");
}

fn check_structure(tree: &SynthTree) {
    let mut names_per_parent: HashSet<(Option<u64>, String)> = HashSet::new();
    let mut last_parent = None;
    let mut finished_parents: HashSet<u64> = HashSet::new();
    for e in tree.iter() {
        // Parent-first, siblings adjacent.
        if let Some(p) = e.parent {
            assert!(p < e.key, "parent after child at {}", e.key);
            assert!(tree.entry(p as usize).is_folder);
            if last_parent != Some(p) {
                if let Some(lp) = last_parent {
                    finished_parents.insert(lp);
                }
                assert!(
                    !finished_parents.contains(&p),
                    "siblings split at {}",
                    e.key
                );
                last_parent = Some(p);
            }
        }
        // Valid Windows names, unique per folder ignoring ASCII case.
        let units = e.name.encode_utf16().count();
        assert!((1..=255).contains(&units), "{:?}", e.name);
        if e.parent.is_some() {
            assert!(
                !e.name
                    .contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|'])
            );
            assert!(!e.name.ends_with([' ', '.']), "{:?}", e.name);
            assert!(!e.name.chars().any(char::is_control));
        }
        assert!(
            names_per_parent.insert((e.parent, e.name.to_ascii_lowercase())),
            "duplicate {:?}",
            tree.full_path(e.key as usize)
        );
        assert_eq!(e.is_folder, e.attributes & FILE_ATTRIBUTE_DIRECTORY != 0);
        assert_eq!(e.is_folder, e.size.is_none());
        assert!((DATE_START..=DATE_END).contains(&e.date_modified));
        assert!((DATE_START..=DATE_END).contains(&e.date_created));
    }
}

#[test]
fn small_tree_structure() {
    let tree = SynthSpec::SMALL.generate().unwrap();
    check_structure(&tree);
    assert_eq!(tree.full_path(0), "C:");
    assert_eq!(tree.full_path(1), "D:");
}

#[test]
fn realistic_shape_at_100k() {
    let tree = SynthSpec::new(100_000).generate().unwrap();
    check_structure(&tree);
    let s = tree.stats();
    assert_eq!(s.folders, 12_000);
    assert!((300..1_000).contains(&s.empty_folders), "{s:?}");
    assert!((15.0..22.0).contains(&s.average_name_bytes), "{s:?}");
    assert!(s.depth_3_to_12 > 0.7, "{s:?}");
    assert!(s.max_depth > 15, "{s:?}");
    assert!(s.paths_over_260 > 0, "{s:?}");
    assert!((1_500..4_000).contains(&s.non_ascii_names), "{s:?}");
    assert!(s.names_at_limit > 5, "{s:?}");
    assert!(s.empty_files > 1_000 && s.huge_files > 10, "{s:?}");
    assert!(s.max_children > 500, "{s:?}");
}

#[test]
fn efu_output_format() {
    let tree = SynthSpec::new(300).generate().unwrap();
    let text = String::from_utf8(tree.efu_bytes()).unwrap();
    let mut lines = text.split("\r\n");
    assert_eq!(
        lines.next(),
        Some("Filename,Size,Date Modified,Date Created,Attributes")
    );
    let first = lines.next().unwrap();
    assert!(first.starts_with("\"C:\\\",,"), "{first}");
    assert!(first.ends_with(",16") || first.ends_with(",18") || first.ends_with(",22"));
    assert!(text.ends_with("\r\n"));
    assert!(!text.contains('\n') || text.matches('\n').count() == text.matches("\r\n").count());
    assert_eq!(text.matches("\r\n").count(), tree.len() + 1);
    for (i, line) in text.split("\r\n").skip(1).take(tree.len()).enumerate() {
        let e = tree.entry(i);
        let path = tree.full_path(i);
        let quoted = if e.is_folder {
            format!("\"{path}\\\",")
        } else {
            format!("\"{path}\",")
        };
        assert!(line.starts_with(&quoted), "{line}");
    }
}

#[test]
fn synth_efu_hash_is_pinned() {
    let small = SynthSpec::SMALL.generate().unwrap().efu_hash();
    let million = SynthSpec::ONE_MILLION.generate().unwrap().efu_hash();
    assert_eq!(
        (small, million),
        (SMALL_EFU_HASH, ONE_MILLION_EFU_HASH),
        "generator output changed: {small:#018x}, {million:#018x}"
    );
}

/// Shape and timing report for the presets. Run with
/// `cargo test -p gf-testkit --release -- --ignored --nocapture synth_report`.
#[test]
#[ignore = "report; slow in debug builds"]
fn synth_report() {
    for spec in [SynthSpec::ONE_MILLION, SynthSpec::FIVE_MILLION] {
        let t = std::time::Instant::now();
        let tree = spec.generate().unwrap();
        let generate = t.elapsed();
        let t = std::time::Instant::now();
        let hash = tree.efu_hash();
        let efu = t.elapsed();
        println!(
            "{} entries: generate {generate:?}, EFU write+hash {efu:?}, hash {hash:#018x}\n{:#?}",
            spec.entries,
            tree.stats()
        );
    }
}
