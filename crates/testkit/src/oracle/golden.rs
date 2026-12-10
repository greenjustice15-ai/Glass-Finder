//! Golden files: Everything's results for each corpus query.
//!
//! ```text
//! # gf-oracle golden 1
//! everything 1.5.0.1424
//! tree 0123456789abcdef 20096
//! zone Europe/Berlin
//! now 134000000000000000
//! > {case} Report
//! = 3 120
//! ~ 5 1+3 2 ...
//! ```
//!
//! The header names Everything's version, the oracle tree (FNV-1a of its
//! file list and its row count), and the time zone and clock of the run, so
//! date terms are read the same way when the results are compared. Each
//! query is its corpus line after `>`, then the folder and file counts
//! after `=`, then the results in Everything's order (name, ascending).
//! The empty search (`{}`) lists every row after `:`; that order is the
//! name order of the whole tree. Every other result is a part of it in the
//! same order, so it is written after `~` as positions in that order:
//! each token is the gap to the previous position (the first counts from
//! -1), and `d+n` adds the `n` positions that follow. A result that is not
//! in that order is written as rows after `:`. `!` holds an error instead
//! (Everything refused the search), and `?` a reported path that is not in
//! the tree.

use super::corpus::Query;
use std::fmt::Write as _;

/// Golden file format version.
pub const FORMAT: u32 = 1;

/// The run a golden file comes from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Header {
    /// Everything's version (`1.5.0.1424`).
    pub everything: String,
    /// FNV-1a 64 of the oracle tree's file list.
    pub tree_hash: u64,
    /// Rows of the oracle tree.
    pub rows: usize,
    /// IANA time zone of the run.
    pub zone: String,
    /// The clock at the run (FILETIME).
    pub now: u64,
}

/// One query's results.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The query.
    pub query: Query,
    /// Everything's folder and file counts.
    pub counts: (u64, u64),
    /// Result rows in Everything's order; `Err` when Everything refused.
    pub rows: Result<Vec<u32>, String>,
    /// Reported paths that are not in the tree.
    pub unknown: Vec<String>,
}

/// A golden file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Golden {
    /// The run.
    pub header: Header,
    /// The queries, in corpus order.
    pub entries: Vec<Entry>,
}

impl Golden {
    /// The file's text.
    pub fn write(&self) -> String {
        let h = &self.header;
        let mut s = String::new();
        let _ = writeln!(s, "# gf-oracle golden {FORMAT}");
        let _ = writeln!(s, "everything {}", h.everything);
        let _ = writeln!(s, "tree {:016x} {}", h.tree_hash, h.rows);
        let _ = writeln!(s, "zone {}", h.zone);
        let _ = writeln!(s, "now {}", h.now);
        let order = self.order();
        let mut rank = vec![u32::MAX; order.map_or(0, <[u32]>::len)];
        if let Some(order) = order {
            for (i, &row) in order.iter().enumerate() {
                if let Some(r) = rank.get_mut(row as usize) {
                    *r = i as u32;
                }
            }
        }
        for e in &self.entries {
            let _ = writeln!(s, "> {}", e.query.line());
            let _ = writeln!(s, "= {} {}", e.counts.0, e.counts.1);
            match &e.rows {
                Ok(rows) if rows.is_empty() => {}
                Ok(rows)
                    if order.is_some_and(|o| !std::ptr::eq(o, rows.as_slice()))
                        && ranked(rows, &rank).is_some() =>
                {
                    let ranks = ranked(rows, &rank).unwrap_or_default();
                    s.push('~');
                    let mut prev: i64 = -1;
                    let mut i = 0;
                    while i < ranks.len() {
                        let mut j = i;
                        while j + 1 < ranks.len() && ranks[j + 1] == ranks[j] + 1 {
                            j += 1;
                        }
                        let gap = i64::from(ranks[i]) - prev;
                        if j > i {
                            let _ = write!(s, " {gap}+{}", j - i);
                        } else {
                            let _ = write!(s, " {gap}");
                        }
                        prev = i64::from(ranks[j]);
                        i = j + 1;
                    }
                    s.push('\n');
                }
                Ok(rows) => {
                    s.push(':');
                    for r in rows {
                        let _ = write!(s, " {r}");
                    }
                    s.push('\n');
                }
                Err(msg) => {
                    let _ = writeln!(s, "! {}", msg.replace('\n', " "));
                }
            }
            for u in &e.unknown {
                let _ = writeln!(s, "? {u}");
            }
        }
        s
    }

    /// The name order of the whole tree: the rows of the empty search.
    fn order(&self) -> Option<&[u32]> {
        self.entries.iter().find_map(|e| match &e.rows {
            Ok(rows)
                if e.query.text.is_empty()
                    && e.query.flags == super::corpus::Flags::default()
                    && rows.len() == self.header.rows =>
            {
                Some(rows.as_slice())
            }
            _ => None,
        })
    }

    /// Reads a golden file.
    ///
    /// # Errors
    ///
    /// Another format version or a malformed line.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut g = Self::default();
        let mut lines = text.lines().enumerate();
        match lines.next() {
            Some((_, l)) if l == format!("# gf-oracle golden {FORMAT}") => {}
            other => return Err(format!("not a golden file of format {FORMAT}: {other:?}")),
        }
        let bad = |n: usize, l: &str| format!("line {}: {l}", n + 1);
        let mut ranked_lines = Vec::new();
        for (n, line) in lines {
            let (tag, rest) = line.split_once(' ').unwrap_or((line, ""));
            match tag {
                "everything" => g.header.everything = rest.to_owned(),
                "tree" => {
                    let (hash, rows) = rest.split_once(' ').ok_or_else(|| bad(n, line))?;
                    g.header.tree_hash = u64::from_str_radix(hash, 16).map_err(|_| bad(n, line))?;
                    g.header.rows = rows.parse().map_err(|_| bad(n, line))?;
                }
                "zone" => g.header.zone = rest.to_owned(),
                "now" => g.header.now = rest.parse().map_err(|_| bad(n, line))?,
                ">" => g.entries.push(Entry {
                    query: Query::parse(rest)?,
                    counts: (0, 0),
                    rows: Ok(Vec::new()),
                    unknown: Vec::new(),
                }),
                "=" | ":" | "~" | "!" | "?" => {
                    let e = g.entries.last_mut().ok_or_else(|| bad(n, line))?;
                    match tag {
                        "=" => {
                            let (a, b) = rest.split_once(' ').ok_or_else(|| bad(n, line))?;
                            e.counts = (
                                a.parse().map_err(|_| bad(n, line))?,
                                b.trim_end().parse().map_err(|_| bad(n, line))?,
                            );
                        }
                        ":" => {
                            e.rows = rest
                                .split_whitespace()
                                .map(|r| r.parse().map_err(|_| bad(n, line)))
                                .collect();
                        }
                        "~" => ranked_lines.push((g.entries.len() - 1, n, rest)),
                        "!" => e.rows = Err(rest.to_owned()),
                        _ => e.unknown.push(rest.to_owned()),
                    }
                }
                _ if line.starts_with('#') || line.trim().is_empty() => {}
                _ => return Err(bad(n, line)),
            }
        }
        if !ranked_lines.is_empty() {
            let order = g
                .order()
                .ok_or("positions without the empty search's order")?
                .to_vec();
            for (entry, n, rest) in ranked_lines {
                let mut rows = Vec::new();
                let mut prev: i64 = -1;
                for token in rest.split_whitespace() {
                    let (gap, more) = token.split_once('+').unwrap_or((token, "0"));
                    let gap: i64 = gap.parse().map_err(|_| bad(n, rest))?;
                    let more: i64 = more.parse().map_err(|_| bad(n, rest))?;
                    for k in prev + gap..=prev + gap + more {
                        let row = usize::try_from(k).ok().and_then(|k| order.get(k));
                        rows.push(*row.ok_or_else(|| bad(n, rest))?);
                    }
                    prev += gap + more;
                }
                g.entries[entry].rows = Ok(rows);
            }
        }
        Ok(g)
    }
}

/// The positions of `rows` in the order, when they follow it.
fn ranked(rows: &[u32], rank: &[u32]) -> Option<Vec<u32>> {
    let ranks: Vec<u32> = rows
        .iter()
        .map(|&r| rank.get(r as usize).copied().filter(|&k| k != u32::MAX))
        .collect::<Option<_>>()?;
    ranks.windows(2).all(|w| w[0] < w[1]).then_some(ranks)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn golden_round_trips() {
        let q = |l: &str| Query::parse(l).expect("query");
        let g = Golden {
            header: Header {
                everything: "1.5.0.1424".into(),
                tree_hash: 0x0123_4567_89ab_cdef,
                rows: 6,
                zone: "Europe/Berlin".into(),
                now: 134_000_000_000_000_000,
            },
            entries: vec![
                Entry {
                    query: q("{case} Report"),
                    counts: (1, 2),
                    rows: Ok(vec![5, 0, 3]),
                    unknown: vec![],
                },
                Entry {
                    query: q("{}"),
                    counts: (2, 4),
                    rows: Ok(vec![2, 5, 0, 3, 1, 4]),
                    unknown: vec![],
                },
                Entry {
                    query: q("report"),
                    counts: (0, 4),
                    rows: Ok(vec![2, 0, 3, 4]),
                    unknown: vec![],
                },
                Entry {
                    query: q("x"),
                    counts: (0, 2),
                    rows: Ok(vec![4, 2]),
                    unknown: vec![],
                },
                Entry {
                    query: q("none"),
                    counts: (0, 0),
                    rows: Ok(vec![]),
                    unknown: vec![],
                },
                Entry {
                    query: q("{regex} x("),
                    counts: (0, 0),
                    rows: Err("bad regex".into()),
                    unknown: vec!["Q:\\nope".into()],
                },
            ],
        };
        let text = g.write();
        assert!(text.contains("> {case} Report\n= 1 2\n~ 2+2\n"), "{text}");
        assert!(text.contains("> report\n= 0 4\n~ 1 2+1 2\n"), "{text}");
        assert!(text.contains("> x\n= 0 2\n: 4 2\n"), "{text}");
        assert_eq!(Golden::parse(&text).expect("parse"), g);
        assert!(Golden::parse("# other\n").is_err());
    }
}
