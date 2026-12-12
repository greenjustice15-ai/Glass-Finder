//! Exclusions (PARITY 2.5, M3.7): hidden and system items, excluded
//! folders (paths, wildcard filters, `regex:` filters), include-only folders
//! and files, excluded files; and grafting the roots of one store into
//! another (folder indexes, FAT volumes and file lists next to the NTFS
//! volumes).
//!
//! A filter with a `\` is matched against the full path, one without against
//! the name (D-056). Wildcards are `*` and `?`, case-insensitive; `regex:`
//! filters are case-insensitive regular expressions on the same text.

use super::store::{
    EntryId, IdMap, Kind, Meta, Store, StoreError, UNKNOWN_ATTRIBUTES, UNKNOWN_U64,
};
use regex::Regex;
use std::collections::HashMap;

/// `FILE_ATTRIBUTE_HIDDEN`.
pub const HIDDEN: u32 = 0x2;
/// `FILE_ATTRIBUTE_SYSTEM`.
pub const SYSTEM: u32 = 0x4;

/// One filter of a list.
#[derive(Clone, Debug)]
enum Pattern {
    /// A path or name to compare whole (lower case).
    Exact { text: String, path: bool },
    /// `*` and `?` (lower case).
    Wild { text: String, path: bool },
    /// `regex:`.
    Regex { re: Regex, path: bool },
}

impl Pattern {
    fn parse(text: &str) -> Result<Self, String> {
        let t = text.trim();
        if let Some(r) = t.strip_prefix("regex:") {
            let re = regex::RegexBuilder::new(r)
                .case_insensitive(true)
                .build()
                .map_err(|e| format!("{t}: {e}"))?;
            return Ok(Self::Regex {
                path: r.contains("\\\\"),
                re,
            });
        }
        let path = t.contains('\\');
        let text = t.trim_end_matches('\\').to_lowercase();
        Ok(if text.contains(['*', '?']) {
            Self::Wild { text, path }
        } else {
            Self::Exact { text, path }
        })
    }

    fn matches(&self, path: &str, name: &str) -> bool {
        let pick = |p: bool| if p { path } else { name };
        match self {
            Self::Exact { text, path: p } => pick(*p).to_lowercase() == *text,
            Self::Wild { text, path: p } => wildcard(text, &pick(*p).to_lowercase()),
            Self::Regex { re, path: p } => re.is_match(pick(*p)),
        }
    }

    fn uses_path(&self) -> bool {
        match self {
            Self::Exact { path, .. } | Self::Wild { path, .. } | Self::Regex { path, .. } => *path,
        }
    }
}

/// `*` and `?` over chars (both lower case).
pub fn wildcard(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some((pi, ti));
            pi += 1;
        } else if let Some((sp, st)) = star {
            pi = sp + 1;
            ti = st + 1;
            star = Some((sp, st + 1));
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// Splits Everything's folder list: `"C:\a","D:\b"` or `C:\a,D:\b` (quotes
/// keep commas), or a `;` list.
pub fn split_list(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    for c in text.chars() {
        match c {
            '"' => quoted = !quoted,
            ',' | ';' if !quoted => {
                if !cur.trim().is_empty() {
                    out.push(cur.trim().to_owned());
                }
                cur.clear();
            }
            _ => cur.push(c),
        }
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_owned());
    }
    out
}

/// What the index leaves out.
#[derive(Clone, Debug, Default)]
pub struct Exclusions {
    /// Leave out hidden items.
    pub hidden: bool,
    /// Leave out system items.
    pub system: bool,
    folders: Vec<Pattern>,
    include_only_folders: Vec<String>,
    include_only_files: Vec<Pattern>,
    files: Vec<Pattern>,
}

impl Exclusions {
    /// From Everything's settings: the two flags, `exclude_folders` (a
    /// folder list), `include_only_folders` (a folder list),
    /// `include_only_files` and `exclude_files` (`;` lists).
    ///
    /// # Errors
    ///
    /// A `regex:` filter that does not compile.
    pub fn parse(
        hidden: bool,
        system: bool,
        exclude_folders: &str,
        include_only_folders: &str,
        include_only_files: &str,
        exclude_files: &str,
    ) -> Result<Self, String> {
        let list = |t: &str| -> Result<Vec<Pattern>, String> {
            split_list(t).iter().map(|s| Pattern::parse(s)).collect()
        };
        Ok(Self {
            hidden,
            system,
            folders: list(exclude_folders)?,
            include_only_folders: split_list(include_only_folders)
                .into_iter()
                .map(|s| s.trim_end_matches('\\').to_lowercase())
                .collect(),
            include_only_files: list(include_only_files)?,
            files: list(exclude_files)?,
        })
    }

    /// True when nothing is left out.
    pub fn is_empty(&self) -> bool {
        !self.hidden
            && !self.system
            && self.folders.is_empty()
            && self.include_only_folders.is_empty()
            && self.include_only_files.is_empty()
            && self.files.is_empty()
    }

    /// True when an item's test needs its full path.
    fn needs_path(&self) -> bool {
        !self.include_only_folders.is_empty()
            || self.folders.iter().any(Pattern::uses_path)
            || self.include_only_files.iter().any(Pattern::uses_path)
            || self.files.iter().any(Pattern::uses_path)
    }

    /// True when the hidden or system test needs the attributes column.
    pub fn needs_attributes(&self) -> bool {
        self.hidden || self.system
    }

    /// Whether an item is left out: `path` is its full path (`C:\a\b.txt`),
    /// `name` its name. A left-out folder takes everything below with it.
    pub fn excludes(&self, path: &str, name: &str, folder: bool, attributes: u32) -> bool {
        if (self.hidden && attributes & HIDDEN != 0) || (self.system && attributes & SYSTEM != 0) {
            return true;
        }
        if !self.include_only_folders.is_empty() {
            let p = path.to_lowercase();
            let inside = self.include_only_folders.iter().any(|f| {
                p == *f
                    || p.strip_prefix(f.as_str()).is_some_and(|r| r.starts_with('\\'))
                    // An ancestor of an included folder stays, so the
                    // folder has its parents.
                    || (folder && f.strip_prefix(p.as_str()).is_some_and(|r| r.starts_with('\\')))
            });
            if !inside {
                return true;
            }
        }
        if folder {
            self.folders.iter().any(|f| f.matches(path, name))
        } else {
            (!self.include_only_files.is_empty()
                && !self
                    .include_only_files
                    .iter()
                    .any(|f| f.matches(path, name)))
                || self.files.iter().any(|f| f.matches(path, name))
        }
    }
}

/// Deletes what `ex` leaves out of `store` (roots are kept) and compacts it.
/// Returns the number of entries removed and the id map, or `None` when
/// nothing was removed (the store is unchanged).
pub fn apply(store: &mut Store, ex: &Exclusions) -> Option<(usize, IdMap)> {
    if ex.is_empty() {
        return None;
    }
    let needs_path = ex.needs_path();
    // Folder paths, filled as folders are visited (parents come first in a
    // compacted or built store; otherwise the path is built from the store).
    let mut folder_paths: HashMap<u32, String> = HashMap::new();
    let mut removed = 0;
    let ids: Vec<EntryId> = store.iter().collect();
    for id in ids {
        if !store.is_live(id) || store.is_root(id) {
            if store.is_root(id) && needs_path {
                folder_paths.insert(id.as_u32(), store.full_path(id));
            }
            continue;
        }
        let folder = store.is_folder(id);
        let name = store.name(id).to_string_lossy().into_owned();
        let path = if needs_path {
            let parent = store.parent(id).map_or(String::new(), |p| {
                folder_paths
                    .get(&p.as_u32())
                    .cloned()
                    .unwrap_or_else(|| store.full_path(p))
            });
            format!("{parent}\\{name}")
        } else {
            String::new()
        };
        let attributes = store
            .attributes(id)
            .filter(|&a| a != UNKNOWN_ATTRIBUTES)
            .unwrap_or(0);
        if ex.excludes(&path, &name, folder, attributes) {
            removed += if folder {
                store.delete_subtree(id).unwrap_or(0)
            } else {
                usize::from(store.delete(id).is_ok())
            };
        } else if folder && needs_path {
            folder_paths.insert(id.as_u32(), path);
        }
    }
    if removed == 0 {
        return None;
    }
    Some((removed, store.compact()))
}

/// Deletes the roots of `store` (with their entries) whose names `drop`
/// picks; returns how many entries were deleted.
pub fn delete_roots(store: &mut Store, drop: impl Fn(&str) -> bool) -> usize {
    let old: Vec<EntryId> = store
        .roots()
        .filter(|&r| drop(&store.name(r).to_string_lossy()))
        .collect();
    old.into_iter()
        .map(|r| store.delete_subtree(r).unwrap_or(0))
        .sum()
}

/// Entries deeper than `depth` below the roots `pick` chooses are deleted
/// (a folder index without subfolders keeps depth 1). Returns how many.
pub fn limit_depth(store: &mut Store, depth: u32, pick: impl Fn(&str) -> bool) -> usize {
    let roots: Vec<EntryId> = store
        .roots()
        .filter(|&r| pick(&store.name(r).to_string_lossy()))
        .collect();
    let mut removed = 0;
    let ids: Vec<EntryId> = store.iter().collect();
    for id in ids {
        if !store.is_live(id) || store.depth(id) != depth + 1 {
            continue;
        }
        let mut top = id;
        while let Some(p) = store.parent(top) {
            top = p;
        }
        if roots.contains(&top) {
            removed += if store.is_folder(id) {
                store.delete_subtree(id).unwrap_or(0)
            } else {
                usize::from(store.delete(id).is_ok())
            };
        }
    }
    removed
}

/// What [`graft`] did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Grafted {
    /// Entries copied.
    pub copied: usize,
    /// The new roots in `dst`, with their names, in `src`'s root order.
    pub roots: Vec<(String, EntryId)>,
}

/// Copies every root of `src` with its entries into `dst` (as new roots,
/// next to any of the same name). Returns the number of entries copied.
///
/// # Errors
///
/// When `dst` cannot take more entries.
pub fn graft(dst: &mut Store, src: &Store) -> Result<Grafted, StoreError> {
    let mut map: HashMap<u32, EntryId> = HashMap::with_capacity(src.len());
    let mut pending: Vec<EntryId> = Vec::new();
    let mut copied = 0;
    let copy = |dst: &mut Store,
                map: &mut HashMap<u32, EntryId>,
                id: EntryId|
     -> Result<bool, StoreError> {
        let meta = Meta {
            size: src.size(id).unwrap_or(UNKNOWN_U64),
            date_modified: src.date_modified(id).unwrap_or(UNKNOWN_U64),
            date_created: src.date_created(id).unwrap_or(UNKNOWN_U64),
            date_accessed: src.date_accessed(id).unwrap_or(UNKNOWN_U64),
            attributes: src.attributes(id).unwrap_or(UNKNOWN_ATTRIBUTES),
        };
        let new = match src.parent(id) {
            None => dst.insert_root(src.name(id), &meta)?,
            Some(p) => {
                let Some(&np) = map.get(&p.as_u32()) else {
                    return Ok(false);
                };
                let kind = if src.is_folder(id) {
                    Kind::Folder
                } else {
                    Kind::File
                };
                dst.insert(np, src.name(id), kind, &meta)?
            }
        };
        map.insert(id.as_u32(), new);
        Ok(true)
    };
    for id in src.iter() {
        if !src.is_live(id) {
            continue;
        }
        if copy(dst, &mut map, id)? {
            copied += 1;
        } else {
            pending.push(id);
        }
    }
    // Parents after children (a store changed after it was built): place
    // them in rounds.
    while !pending.is_empty() {
        let before = pending.len();
        let mut rest = Vec::new();
        for id in pending {
            if copy(dst, &mut map, id)? {
                copied += 1;
            } else {
                rest.push(id);
            }
        }
        if rest.len() == before {
            break;
        }
        pending = rest;
    }
    let roots = src
        .roots()
        .filter_map(|r| {
            map.get(&r.as_u32())
                .map(|&n| (src.name(r).to_string_lossy().into_owned(), n))
        })
        .collect();
    Ok(Grafted { copied, roots })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::store::{BuildEntry, Name, StoreBuilder};

    fn store(entries: &[(u64, Option<u64>, &str, bool, u32)]) -> Store {
        let mut b = StoreBuilder::new(crate::index::store::ColumnConfig::ALL);
        for &(key, parent, name, folder, attributes) in entries {
            b.add(BuildEntry {
                key,
                parent,
                name: Name::new(name).unwrap(),
                kind: if folder { Kind::Folder } else { Kind::File },
                meta: Meta {
                    attributes,
                    size: 1,
                    ..Meta::default()
                },
                reconstructed: false,
            })
            .unwrap();
        }
        b.build().0
    }

    fn paths(s: &Store) -> Vec<String> {
        let mut v: Vec<String> = s
            .iter()
            .filter(|&i| s.is_live(i))
            .map(|i| s.full_path(i))
            .collect();
        v.sort();
        v
    }

    fn sample() -> Store {
        store(&[
            (1, None, "C:", true, 0),
            (2, Some(1), "Windows", true, 0),
            (3, Some(2), "notepad.exe", false, 0),
            (4, Some(1), "Users", true, 0),
            (5, Some(4), "a.txt", false, 0),
            (6, Some(4), "secret.txt", false, HIDDEN),
            (7, Some(4), "node_modules", true, 0),
            (8, Some(7), "x.js", false, 0),
            (9, Some(4), "pagefile.sys", false, SYSTEM | HIDDEN),
        ])
    }

    #[test]
    fn wildcards_and_lists() {
        assert!(wildcard("*.txt", "a.txt"));
        assert!(wildcard("a?c", "abc"));
        assert!(!wildcard("*.txt", "a.txt.bak"));
        assert!(wildcard("*", ""));
        assert_eq!(split_list(r#""C:\a,b",D:\c"#), vec![r"C:\a,b", r"D:\c"]);
        assert_eq!(split_list("*.tmp;*.bak; "), vec!["*.tmp", "*.bak"]);
    }

    #[test]
    fn leaves_out_hidden_system_folders_and_files() {
        let mut s = sample();
        let ex = Exclusions::parse(true, false, r"C:\Windows,node_modules", "", "", "").unwrap();
        let (removed, _) = apply(&mut s, &ex).unwrap();
        assert_eq!(paths(&s), vec!["C:", r"C:\Users", r"C:\Users\a.txt"]);
        assert_eq!(removed, 6);

        let mut s = sample();
        let ex = Exclusions::parse(false, false, "regex:^node", "", "*.txt", "a.*").unwrap();
        apply(&mut s, &ex).unwrap();
        assert_eq!(
            paths(&s),
            vec!["C:", r"C:\Users", r"C:\Users\secret.txt", r"C:\Windows"]
        );

        let mut s = sample();
        let ex = Exclusions::parse(false, false, "", r"C:\Users\node_modules", "", "").unwrap();
        apply(&mut s, &ex).unwrap();
        assert_eq!(
            paths(&s),
            vec![
                "C:",
                r"C:\Users",
                r"C:\Users\node_modules",
                r"C:\Users\node_modules\x.js"
            ]
        );

        let mut s = sample();
        assert!(apply(&mut s, &Exclusions::default()).is_none());
        assert!(Exclusions::parse(false, false, "regex:(", "", "", "").is_err());
    }

    #[test]
    fn grafts_deletes_and_limits_roots() {
        let mut dst = sample();
        let src = store(&[
            (1, None, r"D:\Projects", true, 0),
            (2, Some(1), "src", true, 0),
            (3, Some(2), "main.rs", false, 0),
            (4, Some(1), "a.md", false, 0),
        ]);
        let g = graft(&mut dst, &src).unwrap();
        assert_eq!(g.copied, 4);
        assert_eq!(g.roots.len(), 1);
        assert_eq!(dst.full_path(g.roots[0].1), r"D:\Projects");
        assert!(paths(&dst).contains(&r"D:\Projects\src\main.rs".to_owned()));
        assert_eq!(dst.roots().count(), 2);
        assert_eq!(limit_depth(&mut dst, 1, |n| n.contains('\\')), 1);
        let p = paths(&dst);
        assert!(
            p.contains(&r"D:\Projects\src".to_owned())
                && !p.contains(&r"D:\Projects\src\main.rs".to_owned())
        );
        assert!(p.contains(&r"C:\Users\node_modules\x.js".to_owned()));
        assert_eq!(delete_roots(&mut dst, |n| n != "C:"), 3);
        assert_eq!(dst.roots().count(), 1);
    }
}
