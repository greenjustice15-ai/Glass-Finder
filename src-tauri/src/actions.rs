//! File actions on results (M3.5) over a [`Shell`]: copy, move, delete,
//! paste, rename and undo, with what can be undone recorded. The Windows
//! shell is one `Shell` (in `app.rs`); tests use a fake one on a
//! temporary folder.

use crate::fileops::{self, Action, RenameRule, Renamed};
use serde::Serialize;
use std::path::Path;

/// A shell file operation (`gf_winapp::shell::FileOp`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    /// Copy.
    Copy,
    /// Move.
    Move,
    /// To the Recycle Bin.
    Recycle,
    /// Delete permanently.
    Delete,
}

/// Runs file operations with the shell's dialogs.
pub trait Shell {
    /// Runs `op` on `sources` into the folder `to[0]`, or with `paired` onto
    /// one target per source. `Ok(false)` when the user cancelled some of it.
    ///
    /// # Errors
    ///
    /// The shell's error.
    fn run(&self, op: Op, sources: &[String], to: &[String], paired: bool) -> Result<bool, String>;
}

/// What an action did.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Outcome {
    /// False when the user cancelled part of it.
    pub finished: bool,
    /// What to tell the user (the status bar).
    pub message: String,
    /// Paths that failed, with why.
    pub failed: Vec<(String, String)>,
}

fn exists(p: &str) -> bool {
    Path::new(p).exists()
}

fn items(n: usize) -> String {
    if n == 1 {
        "1 item".into()
    } else {
        format!("{n} items")
    }
}

/// Copies or moves `sources` into `folder`. Only items whose target did not
/// exist before and does now (and, for a move, whose source is gone) are
/// recorded for undo, so undo never touches a file that was there before.
///
/// # Errors
///
/// The shell's error.
pub fn transfer(
    shell: &dyn Shell,
    op: Op,
    sources: &[String],
    folder: &str,
) -> Result<(Outcome, Option<Action>), String> {
    let pairs = fileops::into_folder(sources, folder);
    let before: Vec<bool> = pairs.iter().map(|(_, t)| exists(t)).collect();
    let finished = shell.run(op, sources, &[folder.to_string()], false)?;
    let done: Vec<(String, String)> = pairs
        .into_iter()
        .zip(before)
        .filter(|((s, t), was)| !was && exists(t) && (op != Op::Move || !exists(s)))
        .map(|(p, _)| p)
        .collect();
    let verb = if op == Op::Move { "Moved" } else { "Copied" };
    let message = format!("{verb} {} to {folder}", items(done.len()));
    let action = match op {
        _ if done.is_empty() => None,
        Op::Move => Some(Action::Move { pairs: done }),
        _ => Some(Action::Copy {
            created: done.into_iter().map(|(_, t)| t).collect(),
        }),
    };
    Ok((
        Outcome {
            finished,
            message,
            failed: Vec::new(),
        },
        action,
    ))
}

/// Moves `paths` to the Recycle Bin, or deletes them with `permanent`.
///
/// # Errors
///
/// The shell's error.
pub fn delete(
    shell: &dyn Shell,
    paths: &[String],
    permanent: bool,
) -> Result<(Outcome, Option<Action>), String> {
    let op = if permanent { Op::Delete } else { Op::Recycle };
    let finished = shell.run(op, paths, &[], false)?;
    let gone: Vec<String> = paths.iter().filter(|p| !exists(p)).cloned().collect();
    let message = if permanent {
        format!("Deleted {}", items(gone.len()))
    } else {
        format!("Moved {} to the Recycle Bin", items(gone.len()))
    };
    let action = (!permanent && !gone.is_empty()).then_some(Action::Recycle { paths: gone });
    Ok((
        Outcome {
            finished,
            message,
            failed: Vec::new(),
        },
        action,
    ))
}

/// The folder a paste goes into: the selected folder, or the folder of the
/// selected file.
pub fn paste_folder(path: &str, is_folder: bool) -> String {
    if is_folder {
        path.trim_end_matches('\\').to_string()
            + if path.ends_with(":\\") || path.ends_with(':') {
                "\\"
            } else {
                ""
            }
    } else {
        match path.rfind('\\') {
            Some(i) if path[..i].ends_with(':') => path[..=i].to_string(),
            Some(i) => path[..i].to_string(),
            None => path.to_string(),
        }
    }
}

/// Renames the items at `paths` to `names` (each in its own folder) after
/// checking them; nothing runs when a check fails.
///
/// # Errors
///
/// The first problem of the plan.
pub fn rename(paths: &[String], names: &[String]) -> Result<(Outcome, Option<Action>), String> {
    let plan = fileops::plan(paths, names, Path::exists);
    if let Some(p) = plan.iter().find(|p| p.problem.is_some()) {
        return Err(format!(
            "{}: {}",
            p.to,
            p.problem.clone().unwrap_or_default()
        ));
    }
    let pairs: Vec<(String, String)> = plan
        .into_iter()
        .filter(|p| {
            !p.from.ends_with(&format!("\\{}", p.to)) && !p.from.ends_with(&format!("/{}", p.to))
        })
        .map(|p| {
            let i = p.from.rfind(['\\', '/']).map_or(0, |i| i + 1);
            let to = format!("{}{}", &p.from[..i], p.to);
            (p.from, to)
        })
        .collect();
    let Renamed { done, failed } = fileops::rename_all(&pairs);
    let message = format!("Renamed {}", items(done.len()));
    let action = (!done.is_empty()).then_some(Action::Move { pairs: done });
    Ok((
        Outcome {
            finished: failed.is_empty(),
            message,
            failed,
        },
        action,
    ))
}

/// The new names of `paths` under `rule`, with their problems (the preview
/// of the multi-file rename).
///
/// # Errors
///
/// A rule that cannot make names (a bad regex).
pub fn preview(paths: &[String], rule: &RenameRule) -> Result<Vec<fileops::PlannedRename>, String> {
    let names: Vec<String> = paths
        .iter()
        .map(|p| p.rsplit(['\\', '/']).next().unwrap_or(p).to_string())
        .collect();
    let new = fileops::new_names(&names, rule)?;
    Ok(fileops::plan(paths, &new, Path::exists))
}

/// Undoes `action`: renames back, moves back, or moves copies to the
/// Recycle Bin.
///
/// # Errors
///
/// When it cannot be undone (a delete) or the shell fails.
pub fn undo(shell: &dyn Shell, action: &Action) -> Result<Outcome, String> {
    match action {
        Action::Move { pairs } => {
            let back = fileops::inverse(pairs);
            let same_folder = back
                .iter()
                .all(|(a, b)| parent(a).eq_ignore_ascii_case(parent(b)));
            if same_folder {
                let Renamed { done, failed } = fileops::rename_all(&back);
                Ok(Outcome {
                    finished: failed.is_empty(),
                    message: format!("Undid the rename of {}", items(done.len())),
                    failed,
                })
            } else {
                let (from, to): (Vec<String>, Vec<String>) = back.into_iter().unzip();
                let finished = shell.run(Op::Move, &from, &to, true)?;
                Ok(Outcome {
                    finished,
                    message: format!("Moved {} back", items(from.len())),
                    failed: Vec::new(),
                })
            }
        }
        Action::Copy { created } => {
            let finished = shell.run(Op::Recycle, created, &[], false)?;
            Ok(Outcome {
                finished,
                message: format!("Moved {} copies to the Recycle Bin", created.len()),
                failed: Vec::new(),
            })
        }
        Action::Recycle { .. } => {
            Err("Items in the Recycle Bin are restored from the Recycle Bin.".into())
        }
    }
}

fn parent(path: &str) -> &str {
    path.rfind(['\\', '/']).map_or("", |i| &path[..i])
}

/// An open command from the settings (`open_file_command2`, ...): `$exec(...)`
/// or a plain command line, with `%1` (or `$filename`) replaced by the
/// quoted path, the path appended when neither is there. Returns the program
/// and the rest of the command line, or `None` when the setting is empty.
pub fn command_line(template: &str, path: &str) -> Option<(String, String)> {
    let mut t = template.trim();
    if let Some(inner) = t.strip_prefix("$exec(").and_then(|s| s.strip_suffix(')')) {
        t = inner.trim();
    }
    if t.is_empty() {
        return None;
    }
    let quoted = format!("\"{path}\"");
    let has_slot = t.contains("%1") || t.contains("$filename");
    // %1 already in quotes stays one pair of quotes.
    let mut line = t
        .replace("\"%1\"", &quoted)
        .replace("%1", &quoted)
        .replace("\"$filename\"", &quoted)
        .replace("$filename", &quoted);
    if !has_slot {
        line = format!("{line} {quoted}");
    }
    let (program, rest) = if let Some(s) = line.strip_prefix('"') {
        let end = s.find('"')?;
        (s[..end].to_string(), s[end + 1..].trim_start().to_string())
    } else {
        match line.split_once(' ') {
            Some((p, r)) => (p.to_string(), r.trim_start().to_string()),
            None => (line.clone(), String::new()),
        }
    };
    Some((program, rest))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::path::PathBuf;

    /// A shell that copies, moves and deletes with `std::fs` and records
    /// what it was asked.
    #[derive(Default)]
    struct FakeShell(RefCell<Vec<(Op, usize, bool)>>);

    impl Shell for FakeShell {
        fn run(
            &self,
            op: Op,
            sources: &[String],
            to: &[String],
            paired: bool,
        ) -> Result<bool, String> {
            self.0.borrow_mut().push((op, sources.len(), paired));
            for (i, s) in sources.iter().enumerate() {
                let target = if paired {
                    PathBuf::from(&to[i])
                } else if let Some(folder) = to.first() {
                    Path::new(folder).join(Path::new(s).file_name().unwrap())
                } else {
                    PathBuf::new()
                };
                match op {
                    Op::Copy => {
                        if !target.exists() {
                            std::fs::copy(s, &target).map_err(|e| e.to_string())?;
                        }
                    }
                    Op::Move => std::fs::rename(s, &target).map_err(|e| e.to_string())?,
                    Op::Recycle | Op::Delete => {
                        std::fs::remove_file(s).map_err(|e| e.to_string())?
                    }
                }
            }
            Ok(true)
        }
    }

    fn temp(tag: &str) -> (PathBuf, impl Fn(&str) -> String) {
        let dir = std::env::temp_dir().join(format!("gf-actions-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("a")).unwrap();
        std::fs::create_dir_all(dir.join("b")).unwrap();
        let d = dir.clone();
        (dir, move |n: &str| d.join(n).to_string_lossy().into_owned())
    }

    #[test]
    fn copies_and_moves_record_only_new_items() {
        let (dir, p) = temp("transfer");
        std::fs::write(p("a/x.txt"), "x").unwrap();
        std::fs::write(p("a/y.txt"), "y").unwrap();
        std::fs::write(p("b/y.txt"), "old").unwrap();
        let shell = FakeShell::default();
        let (out, action) =
            transfer(&shell, Op::Copy, &[p("a/x.txt"), p("a/y.txt")], &p("b")).unwrap();
        assert_eq!(out.message, format!("Copied 1 item to {}", p("b")));
        // y.txt was there before: not recorded, so undo leaves it alone.
        let Some(Action::Copy { created }) = action.clone() else {
            panic!("{action:?}")
        };
        assert_eq!(created.len(), 1);
        assert!(created[0].ends_with("x.txt"));
        undo(&shell, &action.unwrap()).unwrap();
        assert!(!Path::new(&p("b/x.txt")).exists());
        assert_eq!(std::fs::read_to_string(p("b/y.txt")).unwrap(), "old");

        let (_, action) = transfer(&shell, Op::Move, &[p("a/x.txt")], &p("b")).unwrap();
        assert!(Path::new(&p("b/x.txt")).exists());
        let out = undo(&shell, &action.unwrap()).unwrap();
        assert_eq!(out.message, "Moved 1 item back");
        assert!(Path::new(&p("a/x.txt")).exists());
        assert_eq!(shell.0.borrow().last(), Some(&(Op::Move, 1, true)));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn deletes_renames_and_undo() {
        let (dir, p) = temp("rename");
        std::fs::write(p("a/x.txt"), "x").unwrap();
        std::fs::write(p("a/z.txt"), "z").unwrap();
        let shell = FakeShell::default();
        let preview = preview(
            &[p("a/x.txt"), p("a/z.txt")],
            &RenameRule::Case {
                case: "upper".into(),
            },
        )
        .unwrap();
        assert_eq!(preview[0].to, "X.TXT");
        let (out, action) = rename(&[p("a/x.txt")], &["w.txt".into()]).unwrap();
        assert_eq!(out.message, "Renamed 1 item");
        assert!(Path::new(&p("a/w.txt")).exists());
        assert!(
            rename(&[p("a/w.txt")], &["z.txt".into()])
                .unwrap_err()
                .contains("already exists")
        );
        let out = undo(&shell, &action.unwrap()).unwrap();
        assert_eq!(out.message, "Undid the rename of 1 item");
        assert!(Path::new(&p("a/x.txt")).exists());
        let (out, action) = delete(&shell, &[p("a/z.txt")], false).unwrap();
        assert_eq!(out.message, "Moved 1 item to the Recycle Bin");
        assert!(undo(&shell, &action.unwrap()).is_err());
        let (_, action) = delete(&shell, &[p("a/x.txt")], true).unwrap();
        assert!(action.is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn paste_folders_and_open_commands() {
        assert_eq!(paste_folder("C:\\docs", true), "C:\\docs");
        assert_eq!(paste_folder("C:\\docs\\a.txt", false), "C:\\docs");
        assert_eq!(paste_folder("C:\\a.txt", false), "C:\\");
        assert_eq!(paste_folder("C:\\", true), "C:\\");
        assert_eq!(
            command_line("$exec(\"C:\\Tools\\fm.exe\" /select,\"%1\")", "C:\\a b"),
            Some(("C:\\Tools\\fm.exe".into(), "/select,\"C:\\a b\"".into()))
        );
        assert_eq!(
            command_line("totalcmd.exe /O", "C:\\x"),
            Some(("totalcmd.exe".into(), "/O \"C:\\x\"".into()))
        );
        assert_eq!(command_line("  ", "C:\\x"), None);
    }
}
