//! File lists outside the index (M3.7c): a list opened in place of the index
//! (EFU-008) and the File List Editor (EFU-010).
//!
//! The editor keeps the list's rows as they are (in order, duplicates
//! allowed) and writes them in the EFU format of [`gf_engine::efu::write_efu`];
//! other formats go through a store read back from those rows.

use gf_engine::efu::{EfuReadOptions, ExportColumn, ExportFormat, read_efu, read_efu_file};
use gf_engine::index::store::{ColumnConfig, Store, UNKNOWN_ATTRIBUTES, UNKNOWN_U64};
use gf_engine::props::{PropertyKind, Value};
use serde::Serialize;
use std::path::{Path, PathBuf};

/// The columns a file list is read with: all it can hold.
pub const COLUMNS: ColumnConfig = ColumnConfig::ALL;

/// Reads a file list as a store (to open it in place of the index).
///
/// # Errors
///
/// A text naming the file and the problem.
pub fn read_store(path: &Path) -> Result<Store, String> {
    let options = EfuReadOptions {
        columns: COLUMNS,
        base_dir: None,
    };
    match read_efu_file(path, &options) {
        Ok(Ok((store, _))) => Ok(store),
        Ok(Err(e)) => Err(format!("{}: {e:?}", path.display())),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// One row of a file list.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    /// The full path, without a trailing `\`.
    pub path: String,
    pub folder: bool,
    pub size: Option<u64>,
    /// FILETIME.
    pub modified: Option<u64>,
    /// FILETIME.
    pub created: Option<u64>,
    pub attributes: Option<u32>,
}

impl Row {
    /// The row of a file or folder on disk; `None` when it is not there.
    pub fn of_path(path: &Path) -> Option<Self> {
        let m = std::fs::symlink_metadata(path).ok()?;
        let time = |t: std::io::Result<std::time::SystemTime>| {
            t.ok().map(gf_engine::source::crawler::filetime)
        };
        Some(Self {
            path: path.to_string_lossy().trim_end_matches('\\').to_owned(),
            folder: m.is_dir(),
            size: (!m.is_dir()).then_some(m.len()),
            modified: time(m.modified()),
            created: time(m.created()),
            attributes: attributes(&m),
        })
    }

    fn key(&self) -> String {
        self.path.to_lowercase()
    }
}

#[cfg(windows)]
fn attributes(m: &std::fs::Metadata) -> Option<u32> {
    use std::os::windows::fs::MetadataExt;
    Some(m.file_attributes())
}

#[cfg(not(windows))]
fn attributes(m: &std::fs::Metadata) -> Option<u32> {
    Some(if m.is_dir() { 16 } else { 0 })
}

/// The rows a file list names (reconstructed folders left out).
///
/// # Errors
///
/// See [`read_store`].
pub fn read_rows(path: &Path) -> Result<Vec<Row>, String> {
    let store = read_store(path)?;
    let known = |v: u64| (v != UNKNOWN_U64).then_some(v);
    Ok(store
        .iter()
        .filter(|&id| !store.is_reconstructed(id))
        .map(|id| {
            let m = store.meta(id);
            let folder = store.is_folder(id);
            Row {
                path: store.full_path(id).trim_end_matches('\\').to_owned(),
                folder,
                size: if folder { None } else { known(m.size) },
                modified: known(m.date_modified),
                created: known(m.date_created),
                attributes: (m.attributes != UNKNOWN_ATTRIBUTES).then_some(m.attributes),
            }
        })
        .collect())
}

/// The rows as an EFU file (UTF-8, CRLF, every column).
pub fn efu_text(rows: &[Row]) -> String {
    let mut out = String::from("Filename,Size,Date Modified,Date Created,Attributes\r\n");
    let num = |v: Option<u64>| v.map(|n| n.to_string()).unwrap_or_default();
    for r in rows {
        let mut name = r.path.replace('"', "\"\"");
        if r.folder {
            name.push('\\');
        }
        let attributes = r.attributes.unwrap_or(if r.folder { 16 } else { 0 });
        out.push_str(&format!(
            "\"{name}\",{},{},{},{attributes}\r\n",
            if r.folder { String::new() } else { num(r.size) },
            num(r.modified),
            num(r.created),
        ));
    }
    out
}

/// The File List Editor's list (EFU-010).
#[derive(Clone, Debug, Default)]
pub struct Editor {
    pub rows: Vec<Row>,
    /// Where it was opened from or last saved.
    pub path: Option<PathBuf>,
    /// Changed since then.
    pub changed: bool,
}

/// What the editor shows.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EditorState {
    pub path: Option<String>,
    pub changed: bool,
    pub rows: Vec<Row>,
}

impl Editor {
    /// A list read from `path`.
    ///
    /// # Errors
    ///
    /// See [`read_store`].
    pub fn open(path: &Path) -> Result<Self, String> {
        Ok(Self {
            rows: read_rows(path)?,
            path: Some(path.to_path_buf()),
            changed: false,
        })
    }

    pub fn state(&self) -> EditorState {
        EditorState {
            path: self.path.as_ref().map(|p| p.to_string_lossy().into_owned()),
            changed: self.changed,
            rows: self.rows.clone(),
        }
    }

    /// Adds the rows of another list (Import). Returns how many.
    ///
    /// # Errors
    ///
    /// See [`read_store`].
    pub fn import(&mut self, path: &Path) -> Result<usize, String> {
        let rows = read_rows(path)?;
        let n = rows.len();
        self.rows.extend(rows);
        self.changed |= n > 0;
        Ok(n)
    }

    /// Adds files and folders from disk; a folder with everything below it
    /// when `subfolders`. Returns how many rows were added.
    pub fn add_paths(&mut self, paths: &[PathBuf], subfolders: bool) -> usize {
        let before = self.rows.len();
        for p in paths {
            if let Some(r) = Row::of_path(p) {
                let folder = r.folder;
                self.rows.push(r);
                if folder && subfolders {
                    self.add_below(p);
                }
            }
        }
        let n = self.rows.len() - before;
        self.changed |= n > 0;
        n
    }

    fn add_below(&mut self, dir: &Path) {
        let Ok(read) = std::fs::read_dir(dir) else {
            return;
        };
        let mut entries: Vec<PathBuf> = read.filter_map(|e| e.ok().map(|e| e.path())).collect();
        entries.sort();
        for p in entries {
            if let Some(r) = Row::of_path(&p) {
                // Links to folders are listed, not followed.
                let walk = r.folder
                    && !std::fs::symlink_metadata(&p).is_ok_and(|m| m.file_type().is_symlink());
                self.rows.push(r);
                if walk {
                    self.add_below(&p);
                }
            }
        }
    }

    /// Removes rows by index.
    pub fn remove(&mut self, rows: &[usize]) -> usize {
        let before = self.rows.len();
        let mut i = 0;
        self.rows.retain(|_| {
            let keep = !rows.contains(&i);
            i += 1;
            keep
        });
        let n = before - self.rows.len();
        self.changed |= n > 0;
        n
    }

    /// Keeps the last row of each path (case ignored), as a reader would.
    pub fn remove_duplicates(&mut self) -> usize {
        let before = self.rows.len();
        let mut seen = std::collections::HashSet::new();
        let mut keep: Vec<Row> = Vec::with_capacity(before);
        for r in self.rows.drain(..).rev() {
            if seen.insert(r.key()) {
                keep.push(r);
            }
        }
        keep.reverse();
        self.rows = keep;
        let dropped = before - self.rows.len();
        self.changed |= dropped > 0;
        dropped
    }

    /// Reads every row again from disk (Update): sizes, dates and attributes
    /// are refreshed and rows no longer there dropped. Returns (refreshed,
    /// dropped).
    pub fn update(&mut self) -> (usize, usize) {
        let before = self.rows.len();
        let mut refreshed = 0;
        let rows = std::mem::take(&mut self.rows);
        for r in rows {
            if let Some(now) = Row::of_path(Path::new(&r.path)) {
                if now != r {
                    refreshed += 1;
                }
                self.rows.push(now);
            }
        }
        let dropped = before - self.rows.len();
        self.changed |= refreshed + dropped > 0;
        (refreshed, dropped)
    }

    /// Writes the list to `path` (Save, Save As) in EFU.
    ///
    /// # Errors
    ///
    /// The write error.
    pub fn save(&mut self, path: &Path) -> Result<(), String> {
        std::fs::write(path, efu_text(&self.rows))
            .map_err(|e| format!("{}: {e}", path.display()))?;
        self.path = Some(path.to_path_buf());
        self.changed = false;
        Ok(())
    }

    /// Writes the list to `path` in `format` (Export); EFU as [`Editor::save`]
    /// but without becoming the list's file.
    ///
    /// # Errors
    ///
    /// The write error.
    pub fn export(&self, path: &Path, format: ExportFormat) -> Result<(), String> {
        let fail = |e: std::io::Error| format!("{}: {e}", path.display());
        if format == ExportFormat::Efu {
            return std::fs::write(path, efu_text(&self.rows)).map_err(fail);
        }
        // The rows in order: one entry each, read back from the EFU form
        // (a repeated path is written once).
        let options = EfuReadOptions {
            columns: COLUMNS,
            base_dir: None,
        };
        let (store, _) =
            read_efu(efu_text(&self.rows).as_bytes(), &options).map_err(|e| format!("{e:?}"))?;
        let by_path: std::collections::HashMap<String, gf_engine::index::store::EntryId> = store
            .iter()
            .map(|id| {
                (
                    store.full_path(id).trim_end_matches('\\').to_lowercase(),
                    id,
                )
            })
            .collect();
        let mut seen = std::collections::HashSet::new();
        let ids: Vec<_> = self
            .rows
            .iter()
            .filter_map(|r| by_path.get(&r.key()).copied())
            .filter(|id| seen.insert(*id))
            .collect();
        let heads = [
            ("Filename", PropertyKind::Text),
            ("Size", PropertyKind::Size),
            ("Date Modified", PropertyKind::Date),
            ("Date Created", PropertyKind::Date),
            ("Attributes", PropertyKind::Number),
        ]
        .map(|(title, kind)| ExportColumn {
            title: title.into(),
            kind,
        });
        let file = std::fs::File::create(path).map_err(fail)?;
        let known = |v: u64| {
            if v == UNKNOWN_U64 {
                Value::Unknown
            } else {
                Value::Number(v)
            }
        };
        gf_engine::efu::export(
            &store,
            ids.into_iter(),
            format,
            &heads,
            |id| {
                let m = store.meta(id);
                let folder = store.is_folder(id);
                vec![
                    Value::Text(store.full_path(id)),
                    if folder {
                        Value::Unknown
                    } else {
                        known(m.size)
                    },
                    known(m.date_modified),
                    known(m.date_created),
                    Value::Number(u64::from(if m.attributes == UNKNOWN_ATTRIBUTES {
                        if folder { 16 } else { 0 }
                    } else {
                        m.attributes
                    })),
                ]
            },
            file,
        )
        .map_err(fail)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dir(PathBuf);
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn dir(tag: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("gf-filelist-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("sub")).unwrap();
        std::fs::write(d.join("a.txt"), "aaa").unwrap();
        std::fs::write(d.join("sub").join("b.txt"), "b").unwrap();
        Dir(d)
    }

    #[test]
    fn edits_saves_and_reads_back_a_list() {
        let d = dir("edit");
        let mut e = Editor::default();
        assert_eq!(
            e.add_paths(std::slice::from_ref(&d.0), true),
            4,
            "the folder, a.txt, sub, sub\\b.txt"
        );
        assert!(e.changed);
        assert_eq!(e.rows[1].size, Some(3));
        assert!(e.rows[2].folder);
        // The same file again, then duplicates removed (the last kept).
        e.add_paths(&[d.0.join("a.txt")], false);
        assert_eq!(e.rows.len(), 5);
        assert_eq!(e.remove_duplicates(), 1);
        assert_eq!(e.rows.len(), 4);
        assert!(e.rows[3].path.ends_with("a.txt"));
        let list = d.0.join("list.efu");
        e.save(&list).unwrap();
        assert!(!e.changed);
        let back = Editor::open(&list).unwrap();
        let mut a: Vec<String> = back.rows.iter().map(|r| r.path.clone()).collect();
        let mut b: Vec<String> = e.rows.iter().map(|r| r.path.clone()).collect();
        a.sort();
        b.sort();
        assert_eq!(a, b);
        // Import adds the rows of another list.
        let mut other = Editor::default();
        assert_eq!(other.import(&list).unwrap(), 4);
        // Update drops what is gone and refreshes what changed.
        std::fs::remove_file(d.0.join("sub").join("b.txt")).unwrap();
        std::fs::write(d.0.join("a.txt"), "longer").unwrap();
        let (refreshed, dropped) = other.update();
        assert_eq!(dropped, 1);
        assert!(refreshed >= 1);
        assert_eq!(
            other
                .rows
                .iter()
                .find(|r| r.path.ends_with("a.txt"))
                .unwrap()
                .size,
            Some(6)
        );
        assert_eq!(other.remove(&[0]), 1);
        assert_eq!(other.rows.len(), 2);
    }

    #[test]
    fn exports_and_writes_quoted_names() {
        let d = dir("export");
        let rows = vec![
            Row {
                path: r#"D:\x\say "hi".txt"#.into(),
                size: Some(5),
                ..Row::default()
            },
            Row {
                path: r"D:\x".into(),
                folder: true,
                ..Row::default()
            },
        ];
        let text = efu_text(&rows);
        assert_eq!(
            text,
            "Filename,Size,Date Modified,Date Created,Attributes\r\n\"D:\\x\\say \"\"hi\"\".txt\",5,,,0\r\n\"D:\\x\\\",,,,16\r\n"
        );
        let e = Editor {
            rows,
            ..Editor::default()
        };
        let txt = d.0.join("out.txt");
        e.export(&txt, ExportFormat::Txt).unwrap();
        let got = std::fs::read_to_string(&txt).unwrap();
        assert!(got.contains(r#"D:\x\say "hi".txt"#), "{got}");
        let m3u = d.0.join("out.m3u");
        e.export(&m3u, ExportFormat::M3u).unwrap();
        assert!(
            std::fs::read_to_string(&m3u)
                .unwrap()
                .starts_with("#EXTM3U")
        );
        let csv = d.0.join("out.csv");
        e.export(&csv, ExportFormat::Csv).unwrap();
        assert!(std::fs::read_to_string(&csv).unwrap().contains("Filename"));
    }
}
