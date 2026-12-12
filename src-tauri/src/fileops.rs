//! File actions that do not need the shell (M3.5): name checks, the
//! multi-file rename (ACT-009, ACT-010), renames on disk with swaps, and
//! the undo history (ACT-015). Copy, move and delete go through the shell
//! (`gf_winapp::shell`) and are recorded here.

use regex::RegexBuilder;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Why a new name cannot be used, or `None` when it can (Windows rules).
pub fn name_problem(name: &str) -> Option<&'static str> {
    if name.is_empty() {
        return Some("The name is empty.");
    }
    if name.chars().any(|c| {
        matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || (c as u32) < 32
    }) {
        return Some("A file name cannot contain any of these characters: \\ / : * ? \" < > |");
    }
    if name.ends_with(' ') || name.ends_with('.') {
        return Some("A file name cannot end with a space or a period.");
    }
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit()
            && stem.as_bytes()[3] != b'0');
    if reserved {
        return Some("The name is reserved by Windows.");
    }
    if name.len() > 255 {
        return Some("The name is longer than 255 characters.");
    }
    None
}

/// How the multi-file rename makes new names (Advanced Rename).
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "mode"
)]
pub enum RenameRule {
    /// Everything's old and new format: `*` and `?` in `old` capture text
    /// that `%1` to `%9` put back in `new` (`*.txt` → `%1.bak`). A name the
    /// old format does not match is kept.
    Format { old: String, new: String },
    /// Replace every `find` with `replace`.
    Replace {
        find: String,
        replace: String,
        match_case: bool,
    },
    /// A regex and its replacement (`$1`, `${name}`).
    Regex {
        pattern: String,
        replace: String,
        match_case: bool,
    },
    /// Upper case, lower case or title case (`case`: upper, lower, title).
    Case { case: String },
    /// `before` + a number + `after`, counting from `start` by `step`, the
    /// number zero-padded to `digits`; `keep_extension` keeps each name's
    /// extension.
    Number {
        before: String,
        after: String,
        start: i64,
        step: i64,
        digits: usize,
        keep_extension: bool,
    },
    /// The names as typed, one per item (Edit All Names).
    List { names: Vec<String> },
}

/// Whether a rule applies to the whole name or keeps the extension apart.
fn split_ext(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    }
}

/// The new names of `names` under `rule`, in order.
///
/// # Errors
///
/// A regex that does not compile, or a list with the wrong number of names.
pub fn new_names(names: &[String], rule: &RenameRule) -> Result<Vec<String>, String> {
    match rule {
        RenameRule::Format { old, new } => {
            let re = format_regex(old)?;
            Ok(names
                .iter()
                .map(|n| match re.captures(n) {
                    Some(c) => {
                        let mut out = String::new();
                        let mut chars = new.chars().peekable();
                        while let Some(ch) = chars.next() {
                            match (ch, chars.peek().copied()) {
                                ('%', Some(d @ '1'..='9')) => {
                                    chars.next();
                                    let i = d as usize - '0' as usize;
                                    out.push_str(c.get(i).map_or("", |m| m.as_str()));
                                }
                                ('%', Some('%')) => {
                                    chars.next();
                                    out.push('%');
                                }
                                _ => out.push(ch),
                            }
                        }
                        out
                    }
                    None => n.clone(),
                })
                .collect())
        }
        RenameRule::Replace {
            find,
            replace,
            match_case,
        } => {
            if find.is_empty() {
                return Ok(names.to_vec());
            }
            let re = RegexBuilder::new(&regex::escape(find))
                .case_insensitive(!match_case)
                .build()
                .map_err(|e| e.to_string())?;
            Ok(names
                .iter()
                .map(|n| re.replace_all(n, regex::NoExpand(replace)).into_owned())
                .collect())
        }
        RenameRule::Regex {
            pattern,
            replace,
            match_case,
        } => {
            let re = RegexBuilder::new(pattern)
                .case_insensitive(!match_case)
                .build()
                .map_err(|e| e.to_string())?;
            Ok(names
                .iter()
                .map(|n| re.replace_all(n, replace.as_str()).into_owned())
                .collect())
        }
        RenameRule::Case { case } => Ok(names
            .iter()
            .map(|n| match case.as_str() {
                "upper" => n.to_uppercase(),
                "lower" => n.to_lowercase(),
                _ => title_case(n),
            })
            .collect()),
        RenameRule::Number {
            before,
            after,
            start,
            step,
            digits,
            keep_extension,
        } => Ok(names
            .iter()
            .enumerate()
            .map(|(i, n)| {
                let k = start + step * i as i64;
                let num = if k < 0 {
                    format!("-{:0w$}", -k, w = digits.saturating_sub(1))
                } else {
                    format!("{k:0digits$}")
                };
                let ext = if *keep_extension { split_ext(n).1 } else { "" };
                format!("{before}{num}{after}{ext}")
            })
            .collect()),
        RenameRule::List { names: list } => {
            if list.len() != names.len() {
                return Err(format!(
                    "{} names for {} items: one name per line, in order.",
                    list.len(),
                    names.len()
                ));
            }
            Ok(list
                .iter()
                .map(|s| s.trim_end_matches('\r').to_string())
                .collect())
        }
    }
}

/// The regex of an old format: `*` and `?` capture, the rest is literal,
/// case ignored, the whole name.
fn format_regex(old: &str) -> Result<regex::Regex, String> {
    let mut re = String::from("^");
    for ch in old.chars() {
        match ch {
            '*' => re.push_str("(.*?)"),
            '?' => re.push_str("(.)"),
            c => re.push_str(&regex::escape(&c.to_string())),
        }
    }
    re.push('$');
    RegexBuilder::new(&re)
        .case_insensitive(true)
        .build()
        .map_err(|e| e.to_string())
}

fn title_case(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut start = true;
    for c in name.chars() {
        if start {
            out.extend(c.to_uppercase());
        } else {
            out.extend(c.to_lowercase());
        }
        start = !c.is_alphanumeric() && c != '\'';
    }
    out
}

/// One planned rename and whether it can run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlannedRename {
    /// The full path now.
    pub from: String,
    /// The new name (in the same folder).
    pub to: String,
    /// Why it cannot run; `None` when it can or the name is unchanged.
    pub problem: Option<String>,
}

/// Checks renames of `paths` to `names`: valid names, no two items to the
/// same name, no name taken by a file that is not renamed away (case
/// ignored, as Windows does).
pub fn plan(
    paths: &[String],
    names: &[String],
    exists: impl Fn(&Path) -> bool,
) -> Vec<PlannedRename> {
    let leaving: HashSet<String> = paths
        .iter()
        .zip(names)
        .filter(|(p, n)| file_name(p) != n.as_str())
        .map(|(p, _)| p.to_lowercase())
        .collect();
    let mut taken = HashSet::new();
    paths
        .iter()
        .zip(names)
        .map(|(p, n)| {
            let target = sibling(p, n);
            let key = target.to_string_lossy().to_lowercase();
            let problem = if file_name(p) == n.as_str() {
                None
            } else if let Some(why) = name_problem(n) {
                Some(why.to_string())
            } else if !taken.insert(key.clone()) {
                Some("Another item gets the same name.".to_string())
            } else if key != p.to_lowercase() && exists(&target) && !leaving.contains(&key) {
                Some("An item with this name already exists.".to_string())
            } else {
                None
            };
            PlannedRename {
                from: p.clone(),
                to: n.clone(),
                problem,
            }
        })
        .collect()
}

fn file_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

/// The folder part of a full path (Windows or POSIX separators).
fn parent(path: &str) -> &str {
    path.rfind(['\\', '/']).map_or("", |i| &path[..i])
}

fn sibling(path: &str, name: &str) -> PathBuf {
    match path.rfind(['\\', '/']) {
        Some(i) => PathBuf::from(format!("{}{name}", &path[..=i])),
        None => PathBuf::from(name),
    }
}

/// One file action, recorded for undo.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Action {
    /// Renames or moves: each `(from, to)` full path.
    Move { pairs: Vec<(String, String)> },
    /// Copies: the new full paths.
    Copy { created: Vec<String> },
    /// Moves to the Recycle Bin (not undone here: restore from the bin).
    Recycle { paths: Vec<String> },
}

impl Action {
    /// What Edit > Undo says.
    pub fn label(&self) -> String {
        let n = |k: usize, one: &str, many: &str| {
            if k == 1 {
                one.to_string()
            } else {
                format!("{k} {many}")
            }
        };
        match self {
            Self::Move { pairs } => {
                let renamed = pairs
                    .iter()
                    .all(|(a, b)| parent(a).eq_ignore_ascii_case(parent(b)));
                if renamed {
                    format!("Undo Rename ({})", n(pairs.len(), "1 item", "items"))
                } else {
                    format!("Undo Move ({})", n(pairs.len(), "1 item", "items"))
                }
            }
            Self::Copy { created } => {
                format!("Undo Copy ({})", n(created.len(), "1 item", "items"))
            }
            Self::Recycle { paths } => {
                format!("Undo Delete ({})", n(paths.len(), "1 item", "items"))
            }
        }
    }

    /// Whether Glass Finder can undo it itself.
    pub fn undoable(&self) -> bool {
        !matches!(self, Self::Recycle { .. })
    }
}

/// The undo history: the last actions, newest last (Edit > Undo History).
#[derive(Debug, Default)]
pub struct UndoHistory {
    done: Vec<Action>,
}

/// How many actions the undo history keeps.
pub const UNDO_LIMIT: usize = 100;

impl UndoHistory {
    /// Records an action.
    pub fn push(&mut self, action: Action) {
        self.done.push(action);
        if self.done.len() > UNDO_LIMIT {
            self.done.remove(0);
        }
    }

    /// The actions, newest first.
    pub fn list(&self) -> Vec<Action> {
        self.done.iter().rev().cloned().collect()
    }

    /// Takes the newest action to undo it.
    pub fn pop(&mut self) -> Option<Action> {
        self.done.pop()
    }
}

/// The renames that undo `pairs` (each `to` back to its `from`), in reverse
/// order.
pub fn inverse(pairs: &[(String, String)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .rev()
        .map(|(a, b)| (b.clone(), a.clone()))
        .collect()
}

/// The outcome of renames: those done, and those that failed with why.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Renamed {
    /// `(from, to)` full paths that were renamed.
    pub done: Vec<(String, String)>,
    /// `(from, why)` for each failure.
    pub failed: Vec<(String, String)>,
}

/// Renames or moves `pairs` of full paths on disk. Swaps and chains
/// (a → b while b → c) work: items whose target is taken by another item of
/// the same batch go through a temporary name first.
pub fn rename_all(pairs: &[(String, String)]) -> Renamed {
    let mut out = Renamed::default();
    let sources: HashSet<String> = pairs.iter().map(|(a, _)| a.to_lowercase()).collect();
    let mut staged = Vec::new();
    for (i, (from, to)) in pairs.iter().enumerate() {
        if from == to {
            continue;
        }
        let blocked =
            to.to_lowercase() != from.to_lowercase() && sources.contains(&to.to_lowercase());
        if blocked {
            let tmp = format!("{from}.gf-rename-{}-{i}", std::process::id());
            match std::fs::rename(from, &tmp) {
                Ok(()) => staged.push((from.clone(), tmp, to.clone())),
                Err(e) => out.failed.push((from.clone(), e.to_string())),
            }
            continue;
        }
        match std::fs::rename(from, to) {
            Ok(()) => out.done.push((from.clone(), to.clone())),
            Err(e) => out.failed.push((from.clone(), e.to_string())),
        }
    }
    for (from, tmp, to) in staged {
        match std::fs::rename(&tmp, &to) {
            Ok(()) => out.done.push((from, to)),
            Err(e) => {
                // Put it back under its old name if that is free.
                let _ = std::fs::rename(&tmp, &from);
                out.failed.push((from, e.to_string()));
            }
        }
    }
    out
}

/// Targets of moving or copying `sources` into `folder`.
pub fn into_folder(sources: &[String], folder: &str) -> Vec<(String, String)> {
    sources
        .iter()
        .map(|s| {
            let sep = if folder.contains('/') && !folder.contains('\\') {
                '/'
            } else {
                '\\'
            };
            let base = folder.trim_end_matches(['\\', '/']);
            (s.clone(), format!("{base}{sep}{}", file_name(s)))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn names_follow_windows_rules() {
        assert_eq!(name_problem("report.pdf"), None);
        assert!(name_problem("").is_some());
        assert!(name_problem("a:b").is_some());
        assert!(name_problem("a.").is_some());
        assert!(name_problem("CON.txt").is_some());
        assert!(name_problem("com1").is_some());
        assert_eq!(name_problem("com0"), None);
        assert_eq!(name_problem("console"), None);
    }

    #[test]
    fn rules_make_new_names() {
        let names = s(&["a.txt", "B.TXT", "notes.md"]);
        let format = RenameRule::Format {
            old: "*.txt".into(),
            new: "%1-old.bak".into(),
        };
        assert_eq!(
            new_names(&names, &format).unwrap(),
            s(&["a-old.bak", "B-old.bak", "notes.md"])
        );
        let replace = RenameRule::Replace {
            find: "t".into(),
            replace: "$x".into(),
            match_case: false,
        };
        assert_eq!(
            new_names(&names, &replace).unwrap(),
            s(&["a.$xx$x", "B.$xX$x", "no$xes.md"])
        );
        let regex = RenameRule::Regex {
            pattern: r"^(\w)(.*)$".into(),
            replace: "${2}_$1".into(),
            match_case: true,
        };
        assert_eq!(
            new_names(&names, &regex).unwrap(),
            s(&[".txt_a", ".TXT_B", "otes.md_n"])
        );
        assert!(
            new_names(
                &names,
                &RenameRule::Regex {
                    pattern: "(".into(),
                    replace: String::new(),
                    match_case: true
                }
            )
            .is_err()
        );
        let title = RenameRule::Case {
            case: "title".into(),
        };
        assert_eq!(
            new_names(&s(&["my FILE o'neil.txt"]), &title).unwrap(),
            s(&["My File O'neil.Txt"])
        );
        let number = RenameRule::Number {
            before: "img_".into(),
            after: String::new(),
            start: 9,
            step: 1,
            digits: 3,
            keep_extension: true,
        };
        assert_eq!(
            new_names(&names, &number).unwrap(),
            s(&["img_009.txt", "img_010.TXT", "img_011.md"])
        );
        assert!(new_names(&names, &RenameRule::List { names: s(&["x"]) }).is_err());
    }

    #[test]
    fn plans_catch_clashes() {
        let paths = s(&["C:\\d\\a.txt", "C:\\d\\b.txt", "C:\\d\\c.txt"]);
        let exists = |p: &Path| {
            p.to_string_lossy().eq_ignore_ascii_case("C:\\d\\taken.txt")
                || p.to_string_lossy().starts_with("C:\\d\\b")
        };
        let plan = plan(&paths, &s(&["b.txt", "x.txt", "taken.txt"]), exists);
        // a → b is fine because b is renamed away.
        assert_eq!(plan[0].problem, None);
        assert_eq!(plan[1].problem, None);
        assert!(
            plan[2]
                .problem
                .as_deref()
                .unwrap()
                .contains("already exists")
        );
        let same = super::plan(&paths, &s(&["x.txt", "X.TXT", "c.txt"]), |_| false);
        assert!(same[1].problem.as_deref().unwrap().contains("same name"));
        assert_eq!(same[2].problem, None);
    }

    #[test]
    fn renames_swap_and_undo() {
        let dir = std::env::temp_dir().join(format!("gf-fileops-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = |n: &str| dir.join(n).to_string_lossy().into_owned();
        std::fs::write(p("a"), "A").unwrap();
        std::fs::write(p("b"), "B").unwrap();
        let pairs = vec![(p("a"), p("b")), (p("b"), p("a"))];
        let r = rename_all(&pairs);
        assert!(r.failed.is_empty(), "{r:?}");
        assert_eq!(std::fs::read_to_string(p("a")).unwrap(), "B");
        let mut history = UndoHistory::default();
        history.push(Action::Move {
            pairs: r.done.clone(),
        });
        assert_eq!(history.list()[0].label(), "Undo Rename (2 items)");
        let Some(Action::Move { pairs }) = history.pop() else {
            panic!()
        };
        assert!(rename_all(&inverse(&pairs)).failed.is_empty());
        assert_eq!(std::fs::read_to_string(p("a")).unwrap(), "A");
        // A missing source fails and is reported.
        let r = rename_all(&[(p("zz"), p("yy"))]);
        assert_eq!(r.failed.len(), 1);
        assert_eq!(into_folder(&[p("a")], "D:\\x")[0].1, "D:\\x\\a");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
