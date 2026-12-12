//! What to index, from the settings (M3.7, PARITY 2.1 to 2.6): which drives
//! by file system and kind, folder indexes, file lists, exclusions and the
//! optional columns. Platform-independent: the app passes the drives
//! `gf_winapp::drives` found.
//!
//! Keys (D-056): `auto_include_*` as Everything names them; per drive
//! `ntfs_volume_paths` with `ntfs_volume_includes` (and `refs_`, `fat_`);
//! `folders` with `folder_subfolders`; `filelists`; the exclusion keys; the
//! `index_*` column keys.

use crate::core::{FolderRoot, IndexExtras};
use crate::settings::Settings;
use crate::sources::Schedule;
use gf_engine::index::exclude::{Exclusions, split_list};
use gf_engine::index::store::ColumnConfig;
use gf_engine::source::crawler::CrawlRoot;
use serde::Serialize;
use std::path::PathBuf;

/// How a drive is attached (as `gf_winapp::DriveKind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum DriveKind {
    Fixed,
    Removable,
    Remote,
    Other,
}

/// A drive the system has.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Drive {
    pub letter: char,
    pub kind: DriveKind,
    pub file_system: String,
}

/// The file system families the options pages are about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Family {
    Ntfs,
    Refs,
    Fat,
    Network,
    /// Not indexed (CD-ROM, RAM disk, unknown, no medium).
    None,
}

impl Family {
    /// The family of a drive.
    pub fn of(d: &Drive) -> Self {
        if d.kind == DriveKind::Remote {
            return Self::Network;
        }
        match d.file_system.to_ascii_uppercase().as_str() {
            "NTFS" => Self::Ntfs,
            "REFS" => Self::Refs,
            "FAT" | "FAT32" | "EXFAT" => Self::Fat,
            _ => Self::None,
        }
    }

    /// The prefix of its per-drive keys.
    fn prefix(self) -> Option<&'static str> {
        match self {
            Self::Ntfs => Some("ntfs"),
            Self::Refs => Some("refs"),
            Self::Fat => Some("fat"),
            Self::Network | Self::None => None,
        }
    }
}

/// The keys whose change means indexing again.
pub const KEYS: &[&str] = &[
    "auto_include_fixed_volumes",
    "auto_include_removable_volumes",
    "auto_include_fixed_refs_volumes",
    "auto_include_removable_refs_volumes",
    "auto_include_fixed_fat_volumes",
    "auto_include_removable_fat_volumes",
    "auto_include_remote_volumes",
    "ntfs_volume_paths",
    "ntfs_volume_includes",
    "refs_volume_paths",
    "refs_volume_includes",
    "fat_volume_paths",
    "fat_volume_includes",
    "folders",
    "folder_subfolders",
    "folder_monitor_changes",
    "folder_update_types",
    "folder_update_ats",
    "folder_update_intervals",
    "folder_update_interval_types",
    "ntfs_volume_monitors",
    "refs_volume_monitors",
    "fat_volume_monitors",
    "filelists",
    "filelist_monitor_changes",
    "exclude_list_enabled",
    "exclude_hidden_files_and_folders",
    "exclude_system_files_and_folders",
    "exclude_folders",
    "include_only_folders",
    "include_only_files",
    "exclude_files",
    "index_size",
    "index_date_modified",
    "index_date_created",
    "index_date_accessed",
    "index_attributes",
];

/// Whether a drive is indexed: its own choice (`*_volume_includes`) or the
/// auto-include setting for its family and kind.
pub fn included(s: &Settings, d: &Drive) -> bool {
    let family = Family::of(d);
    if let Some(p) = family.prefix() {
        let paths = split_list(&s.get(&format!("{p}_volume_paths")));
        let flags = split_list(&s.get(&format!("{p}_volume_includes")));
        let me = format!("{}:", d.letter.to_ascii_uppercase());
        if let Some(i) = paths
            .iter()
            .position(|x| x.trim_end_matches('\\').eq_ignore_ascii_case(&me))
        {
            return flags.get(i).is_none_or(|f| f != "0");
        }
    }
    let removable = d.kind == DriveKind::Removable;
    let key = match (family, removable) {
        (Family::Ntfs, false) => "auto_include_fixed_volumes",
        (Family::Ntfs, true) => "auto_include_removable_volumes",
        (Family::Refs, false) => "auto_include_fixed_refs_volumes",
        (Family::Refs, true) => "auto_include_removable_refs_volumes",
        (Family::Fat, false) => "auto_include_fixed_fat_volumes",
        (Family::Fat, true) => "auto_include_removable_fat_volumes",
        (Family::Network, _) => "auto_include_remote_volumes",
        (Family::None, _) => return false,
    };
    s.flag(key)
}

/// Whether a crawled drive's changes are followed (`*_volume_monitors`; on
/// unless set to 0).
pub fn monitored(s: &Settings, d: &Drive) -> bool {
    let Some(p) = Family::of(d).prefix() else {
        return true;
    };
    let paths = split_list(&s.get(&format!("{p}_volume_paths")));
    let flags = split_list(&s.get(&format!("{p}_volume_monitors")));
    let me = format!("{}:", d.letter.to_ascii_uppercase());
    paths
        .iter()
        .position(|x| x.trim_end_matches('\\').eq_ignore_ascii_case(&me))
        .and_then(|i| flags.get(i))
        .is_none_or(|f| f != "0")
}

/// Sets a drive's own choice.
pub fn set_included(s: &mut Settings, d: &Drive, on: bool) {
    set_flag(s, d, "includes", on);
}

/// Sets whether a crawled drive's changes are followed (M3.7b).
pub fn set_monitored(s: &mut Settings, d: &Drive, on: bool) {
    set_flag(s, d, "monitors", on);
}

/// One of a drive's own flags (`*_volume_includes` or `*_volume_monitors`),
/// kept parallel to `*_volume_paths` (missing flags are on).
fn set_flag(s: &mut Settings, d: &Drive, which: &str, on: bool) {
    let Some(p) = Family::of(d).prefix() else {
        return;
    };
    let pk = format!("{p}_volume_paths");
    let fk = format!("{p}_volume_{which}");
    let mut paths = split_list(&s.get(&pk));
    let mut flags = split_list(&s.get(&fk));
    flags.resize(paths.len(), "1".into());
    let me = format!("{}:", d.letter.to_ascii_uppercase());
    match paths.iter().position(|x| x.eq_ignore_ascii_case(&me)) {
        Some(i) => flags[i] = if on { "1" } else { "0" }.into(),
        None => {
            paths.push(me);
            flags.push(if on { "1" } else { "0" }.into());
        }
    }
    s.set(&pk, &join_list(&paths));
    s.set(&fk, &flags.join(","));
    // The other flag list stays as long as the paths.
    let other = format!(
        "{p}_volume_{}",
        if which == "includes" {
            "monitors"
        } else {
            "includes"
        }
    );
    let mut rest = split_list(&s.get(&other));
    if !rest.is_empty() && rest.len() < paths.len() {
        rest.resize(paths.len(), "1".into());
        s.set(&other, &rest.join(","));
    }
}

/// Everything's list form: quoted when a value has a comma.
pub fn join_list(items: &[String]) -> String {
    items
        .iter()
        .map(|i| {
            if i.contains([',', ';']) {
                format!("\"{i}\"")
            } else {
                i.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(",")
}

/// A folder index's root: named by its full path without the trailing `\`.
pub fn folder_root(path: &str) -> CrawlRoot {
    let name = path.trim_end_matches('\\').to_owned();
    let mut p = name.clone();
    p.push('\\');
    CrawlRoot {
        path: PathBuf::from(p),
        name,
    }
}

/// The plan: the drives to index (as crawl roots; the app's volume source
/// serves the NTFS ones it can) and the extras. Also the problems found
/// (an invalid `regex:` filter: the exclusions are then off).
pub fn plan(s: &Settings, drives: &[Drive]) -> (Vec<CrawlRoot>, IndexExtras, Vec<String>) {
    let roots = drives
        .iter()
        .filter(|d| included(s, d))
        .map(|d| CrawlRoot::drive(d.letter))
        .collect();
    let folders = split_list(&s.get("folders"));
    let list = |k: &str| split_list(&s.get(k));
    let (subfolders, monitor) = (list("folder_subfolders"), list("folder_monitor_changes"));
    let (types, ats, intervals, units) = (
        list("folder_update_types"),
        list("folder_update_ats"),
        list("folder_update_intervals"),
        list("folder_update_interval_types"),
    );
    let at = |v: &[String], i: usize, d: &str| v.get(i).cloned().unwrap_or_else(|| d.to_owned());
    let folders = folders
        .iter()
        .enumerate()
        .map(|(i, f)| FolderRoot {
            root: folder_root(f),
            subfolders: subfolders.get(i).is_none_or(|v| v != "0"),
            monitor: monitor.get(i).is_none_or(|v| v != "0"),
            schedule: Schedule::parse(
                &at(&types, i, "1"),
                &at(&ats, i, "03:00"),
                &at(&intervals, i, "1"),
                &at(&units, i, "1"),
            ),
        })
        .collect();
    // Crawled drives are watched unless their own choice says not
    // (`*_volume_monitors`, parallel to `*_volume_paths`).
    let monitored_volumes = drives
        .iter()
        .filter(|d| included(s, d) && Family::of(d) != Family::Ntfs)
        .filter(|d| monitored(s, d))
        .map(|d| format!("{}:", d.letter.to_ascii_uppercase()))
        .collect();
    let file_lists = split_list(&s.get("filelists"))
        .into_iter()
        .map(PathBuf::from)
        .collect();
    let mut problems = Vec::new();
    let exclusions = if s.flag("exclude_list_enabled") {
        Exclusions::parse(
            s.flag("exclude_hidden_files_and_folders"),
            s.flag("exclude_system_files_and_folders"),
            &s.get("exclude_folders"),
            &s.get("include_only_folders"),
            &s.get("include_only_files"),
            &s.get("exclude_files"),
        )
        .unwrap_or_else(|e| {
            problems.push(format!("Exclude: {e}"));
            Exclusions::default()
        })
    } else {
        Exclusions::default()
    };
    let columns = ColumnConfig {
        size: s.flag("index_size"),
        date_modified: s.flag("index_date_modified"),
        date_created: s.flag("index_date_created"),
        date_accessed: s.flag("index_date_accessed"),
        attributes: s.flag("index_attributes"),
    };
    (
        roots,
        IndexExtras {
            folders,
            file_lists,
            monitor_file_lists: s.flag("filelist_monitor_changes"),
            monitored_volumes,
            exclusions,
            columns,
        },
        problems,
    )
}

/// One drive for the Options pages.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DriveRow {
    pub letter: char,
    pub kind: DriveKind,
    pub file_system: String,
    pub family: Family,
    pub included: bool,
    /// Its changes are followed (crawled drives, M3.7b).
    pub monitored: bool,
}

/// The drives for the Options pages.
pub fn drive_rows(s: &Settings, drives: &[Drive]) -> Vec<DriveRow> {
    drives
        .iter()
        .map(|d| DriveRow {
            letter: d.letter,
            kind: d.kind,
            file_system: d.file_system.clone(),
            family: Family::of(d),
            included: included(s, d),
            monitored: monitored(s, d),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drive(letter: char, kind: DriveKind, fs: &str) -> Drive {
        Drive {
            letter,
            kind,
            file_system: fs.into(),
        }
    }

    #[test]
    fn drives_follow_auto_include_and_their_own_choice() {
        let mut s = Settings::in_memory();
        let c = drive('C', DriveKind::Fixed, "NTFS");
        let e = drive('E', DriveKind::Removable, "NTFS");
        let f = drive('F', DriveKind::Fixed, "exFAT");
        let r = drive('R', DriveKind::Fixed, "ReFS");
        let z = drive('Z', DriveKind::Remote, "");
        let x = drive('X', DriveKind::Other, "CDFS");
        let all = [
            c.clone(),
            e.clone(),
            f.clone(),
            r.clone(),
            z.clone(),
            x.clone(),
        ];
        let names = |s: &Settings| {
            plan(s, &all)
                .0
                .into_iter()
                .map(|r| r.name)
                .collect::<Vec<_>>()
        };
        assert_eq!(names(&s), ["C:"]);
        s.set("auto_include_fixed_fat_volumes", "1");
        s.set("auto_include_remote_volumes", "1");
        assert_eq!(names(&s), ["C:", "F:", "Z:"]);
        set_included(&mut s, &c, false);
        set_included(&mut s, &e, true);
        assert_eq!(names(&s), ["E:", "F:", "Z:"]);
        assert_eq!(s.get("ntfs_volume_paths"), "C:,E:");
        assert_eq!(s.get("ntfs_volume_includes"), "0,1");
        set_included(&mut s, &c, true);
        assert!(included(&s, &c));
        assert!(!included(&s, &x));
        assert_eq!(drive_rows(&s, &all)[3].family, Family::Refs);
        // Crawled drives are watched unless their own flag says not; NTFS
        // drives are not (D-057).
        let watched = |s: &Settings| plan(s, &all).1.monitored_volumes;
        assert_eq!(watched(&s), ["F:", "Z:"]);
        set_monitored(&mut s, &f, false);
        assert_eq!(watched(&s), ["Z:"]);
        assert_eq!(s.get("fat_volume_paths"), "F:");
        assert_eq!(s.get("fat_volume_monitors"), "0");
        set_included(&mut s, &drive('G', DriveKind::Fixed, "FAT32"), true);
        assert_eq!(
            s.get("fat_volume_monitors"),
            "0,1",
            "kept parallel to the paths"
        );
        assert!(!drive_rows(&s, &all)[2].monitored);
    }

    #[test]
    fn folders_lists_exclusions_and_columns() {
        let mut s = Settings::in_memory();
        s.set("folders", r#""D:\Work, old",E:\Photos\"#);
        s.set("folder_subfolders", "1,0");
        s.set("folder_monitor_changes", "0");
        s.set("folder_update_types", "2,0");
        s.set("folder_update_intervals", "30");
        s.set("folder_update_interval_types", "0");
        s.set("filelists", r"D:\lists\a.efu");
        s.set("exclude_hidden_files_and_folders", "1");
        s.set("index_attributes", "1");
        let (_, x, problems) = plan(&s, &[]);
        assert!(problems.is_empty());
        assert_eq!(x.folders.len(), 2);
        assert_eq!(x.folders[0].root.name, r"D:\Work, old");
        assert_eq!(x.folders[1].root.name, r"E:\Photos");
        assert_eq!(x.folders[1].root.path, PathBuf::from(r"E:\Photos\"));
        assert!(x.folders[0].subfolders && !x.folders[1].subfolders);
        assert!(!x.folders[0].monitor && x.folders[1].monitor);
        assert_eq!(x.folders[0].schedule, Schedule::Every { seconds: 1800 });
        assert_eq!(x.folders[1].schedule, Schedule::Never);
        assert!(x.monitor_file_lists);
        assert_eq!(x.file_lists, [PathBuf::from(r"D:\lists\a.efu")]);
        assert!(x.exclusions.hidden);
        assert!(x.columns.attributes && x.columns.size && !x.columns.date_created);
        s.set("exclude_folders", "regex:(");
        assert_eq!(plan(&s, &[]).2.len(), 1);
        s.set("exclude_list_enabled", "0");
        assert!(plan(&s, &[]).1.exclusions.is_empty());
        assert_eq!(
            join_list(&[r"D:\a,b".into(), "E:".into()]),
            r#""D:\a,b",E:"#
        );
    }
}
