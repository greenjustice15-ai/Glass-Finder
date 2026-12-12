//! The index journal (IDX-048, M3.7d): what the live updates changed, newest
//! last, kept in memory up to a size (`journal_max_size`, in KB).

use serde::Serialize;
use std::collections::VecDeque;

/// What happened to an item (Everything's action names).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Create,
    Delete,
    Rename,
    Move,
    Modify,
}

impl Kind {
    fn word(self) -> &'static str {
        match self {
            Self::Create => "Create",
            Self::Delete => "Delete",
            Self::Rename => "Rename",
            Self::Move => "Move",
            Self::Modify => "Modify",
        }
    }

    /// The kind of one applied change, from the counts before and after it.
    pub fn of_stats(
        before: &gf_engine::source::ntfs::entries::ApplyStats,
        after: &gf_engine::source::ntfs::entries::ApplyStats,
    ) -> Option<Self> {
        if after.inserted > before.inserted {
            Some(Self::Create)
        } else if after.deleted > before.deleted {
            Some(Self::Delete)
        } else if after.moved > before.moved {
            Some(Self::Move)
        } else if after.renamed > before.renamed {
            Some(Self::Rename)
        } else if after.updated > before.updated {
            Some(Self::Modify)
        } else {
            None
        }
    }
}

/// The action's name: `File Create`, `Folder Move`, ...
pub fn action_name(kind: Kind, folder: bool) -> String {
    format!("{} {}", if folder { "Folder" } else { "File" }, kind.word())
}

/// The actions, for the journal's filter.
pub fn action_names() -> Vec<String> {
    let kinds = [
        Kind::Create,
        Kind::Delete,
        Kind::Rename,
        Kind::Move,
        Kind::Modify,
    ];
    [true, false]
        .into_iter()
        .flat_map(|folder| kinds.map(|k| action_name(k, folder)))
        .collect()
}

/// One journal row.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    /// Counts up from 1 for each change since the start.
    pub id: u64,
    /// When it was applied (FILETIME).
    pub date: u64,
    pub action: String,
    /// The item's full path (for a move or rename, the new one).
    pub path: String,
}

impl Entry {
    fn bytes(&self) -> usize {
        // The row's own size plus its texts.
        48 + self.action.len() + self.path.len()
    }
}

/// The journal.
#[derive(Debug)]
pub struct Journal {
    entries: VecDeque<Entry>,
    bytes: usize,
    next: u64,
    max_bytes: usize,
}

impl Default for Journal {
    fn default() -> Self {
        Self::new(1024)
    }
}

impl Journal {
    /// A journal holding up to `max_kb` KB.
    pub fn new(max_kb: usize) -> Self {
        Self {
            entries: VecDeque::new(),
            bytes: 0,
            next: 1,
            max_bytes: max_kb.saturating_mul(1024),
        }
    }

    /// Sets the size limit, dropping the oldest rows above it.
    pub fn set_max_kb(&mut self, max_kb: usize) {
        self.max_bytes = max_kb.saturating_mul(1024);
        self.trim();
    }

    pub fn push(&mut self, kind: Kind, folder: bool, path: String, date: u64) {
        let e = Entry {
            id: self.next,
            date,
            action: action_name(kind, folder),
            path,
        };
        self.next += 1;
        self.bytes += e.bytes();
        self.entries.push_back(e);
        self.trim();
    }

    fn trim(&mut self) {
        while self.bytes > self.max_bytes {
            match self.entries.pop_front() {
                Some(e) => self.bytes -= e.bytes(),
                None => break,
            }
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.bytes = 0;
    }

    /// Rows with `action` (all when empty) whose path holds `text` (case
    /// ignored), newest first, at most `limit`.
    pub fn query(&self, action: &str, text: &str, limit: usize) -> Vec<Entry> {
        let text = text.to_lowercase();
        self.entries
            .iter()
            .rev()
            .filter(|e| action.is_empty() || e.action == action)
            .filter(|e| text.is_empty() || e.path.to_lowercase().contains(&text))
            .take(limit)
            .cloned()
            .collect()
    }

    /// Rows as CSV (Export): `ID,Date,Action,Name`, oldest first, dates in
    /// ISO 8601.
    pub fn to_csv(&self, rows: &[Entry]) -> String {
        let mut out = String::from("\u{feff}ID,Date,Action,Name\r\n");
        let mut sorted: Vec<&Entry> = rows.iter().collect();
        sorted.sort_by_key(|e| e.id);
        for e in sorted {
            out.push_str(&format!(
                "{},{},{},\"{}\"\r\n",
                e.id,
                gf_engine::efu::iso8601(e.date),
                e.action,
                e.path.replace('"', "\"\"")
            ));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gf_engine::source::ntfs::entries::ApplyStats;

    #[test]
    fn keeps_newest_rows_within_its_size() {
        let mut j = Journal::new(1);
        for i in 0..100 {
            j.push(Kind::Create, false, format!(r"C:\dir\file-{i}.txt"), 1);
        }
        assert!(j.len() < 100 && j.len() > 5, "{}", j.len());
        let rows = j.query("", "", 3);
        assert_eq!(rows[0].id, 100);
        assert_eq!(rows[0].action, "File Create");
        j.push(Kind::Move, true, r"C:\New Folder".into(), 2);
        assert_eq!(j.query("Folder Move", "", 10).len(), 1);
        assert_eq!(j.query("", "FILE-99", 10).len(), 1);
        let csv = j.to_csv(&j.query("Folder Move", "", 10));
        assert!(csv.contains(r#",Folder Move,"C:\New Folder""#), "{csv}");
        j.set_max_kb(0);
        assert!(j.is_empty());
        assert_eq!(action_names().len(), 10);
    }

    #[test]
    fn classifies_applied_changes() {
        let before = ApplyStats::default();
        let after = |f: fn(&mut ApplyStats)| {
            let mut s = before;
            f(&mut s);
            Kind::of_stats(&before, &s)
        };
        assert_eq!(after(|s| s.inserted += 1), Some(Kind::Create));
        assert_eq!(after(|s| s.deleted += 1), Some(Kind::Delete));
        assert_eq!(
            after(|s| {
                s.renamed += 1;
                s.moved += 1;
            }),
            Some(Kind::Move)
        );
        assert_eq!(after(|s| s.renamed += 1), Some(Kind::Rename));
        assert_eq!(after(|s| s.updated += 1), Some(Kind::Modify));
        assert_eq!(after(|s| s.ignored += 1), None);
    }
}
