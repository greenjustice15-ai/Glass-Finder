//! The query corpus: one query per line of `oracle/corpus.txt`.
//!
//! A line is the search text as typed, optionally after search options in
//! braces: `{case,path} report`. `{}` alone is the empty search. Lines
//! starting with `#` and blank lines are comments. The text is taken as it
//! is after the options and one space (trailing spaces count).

use std::fmt;

/// Search options a corpus line can set (the toggles of Everything's Search
/// menu; all off by default).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Flags {
    /// `case`: Match Case.
    pub case: bool,
    /// `ww`: Match Whole Word.
    pub whole_word: bool,
    /// `path`: Match Path.
    pub path: bool,
    /// `diacritics`: Match Diacritics.
    pub diacritics: bool,
    /// `regex`: Regex.
    pub regex: bool,
    /// `prefix`: Match Prefix.
    pub prefix: bool,
    /// `suffix`: Match Suffix.
    pub suffix: bool,
    /// `nopunc`: Ignore Punctuation.
    pub ignore_punctuation: bool,
    /// `nows`: Ignore White Space.
    pub ignore_whitespace: bool,
}

const NAMES: [&str; 9] = [
    "case",
    "ww",
    "path",
    "diacritics",
    "regex",
    "prefix",
    "suffix",
    "nopunc",
    "nows",
];

impl Flags {
    fn slots(&mut self) -> [&mut bool; 9] {
        [
            &mut self.case,
            &mut self.whole_word,
            &mut self.path,
            &mut self.diacritics,
            &mut self.regex,
            &mut self.prefix,
            &mut self.suffix,
            &mut self.ignore_punctuation,
            &mut self.ignore_whitespace,
        ]
    }

    fn values(self) -> [bool; 9] {
        let mut f = self;
        f.slots().map(|b| *b)
    }

    /// The IPC search flags (`super::ipc::SEARCH_FLAG_*`).
    pub fn ipc(self) -> u32 {
        use super::ipc::*;
        let bits = [
            SEARCH_FLAG_MATCH_CASE,
            SEARCH_FLAG_MATCH_WHOLE_WORD,
            SEARCH_FLAG_MATCH_PATH,
            SEARCH_FLAG_MATCH_DIACRITICS,
            SEARCH_FLAG_REGEX,
            SEARCH_FLAG_MATCH_PREFIX,
            SEARCH_FLAG_MATCH_SUFFIX,
            SEARCH_FLAG_IGNORE_PUNCTUATION,
            SEARCH_FLAG_IGNORE_WHITESPACE,
        ];
        self.values()
            .iter()
            .zip(bits)
            .filter(|(on, _)| **on)
            .fold(0, |acc, (_, b)| acc | b)
    }
}

impl fmt::Display for Flags {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let on: Vec<&str> = self
            .values()
            .iter()
            .zip(NAMES)
            .filter(|(on, _)| **on)
            .map(|(_, n)| n)
            .collect();
        write!(f, "{{{}}}", on.join(","))
    }
}

/// One corpus query.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Query {
    /// The options.
    pub flags: Flags,
    /// The search text.
    pub text: String,
}

impl Query {
    /// The line that names this query in corpus and golden files.
    pub fn line(&self) -> String {
        if self.flags == Flags::default()
            && !self.text.trim().is_empty()
            && !self.text.starts_with(['{', '#'])
        {
            self.text.clone()
        } else if self.text.is_empty() {
            self.flags.to_string()
        } else {
            format!("{} {}", self.flags, self.text)
        }
    }

    /// Reads one line.
    ///
    /// # Errors
    ///
    /// An unknown option name or a missing `}`.
    pub fn parse(line: &str) -> Result<Self, String> {
        let line = line.trim_end_matches(['\r', '\n']);
        let Some(rest) = line.strip_prefix('{') else {
            return Ok(Self {
                flags: Flags::default(),
                text: line.to_owned(),
            });
        };
        let (names, text) = rest
            .split_once('}')
            .ok_or_else(|| format!("{line}: no closing brace"))?;
        let mut flags = Flags::default();
        for name in names.split(',').map(str::trim).filter(|n| !n.is_empty()) {
            let i = NAMES
                .iter()
                .position(|n| *n == name)
                .ok_or_else(|| format!("{line}: unknown option {name}"))?;
            *flags.slots()[i] = true;
        }
        let text = text.strip_prefix(' ').unwrap_or(text);
        Ok(Self {
            flags,
            text: text.to_owned(),
        })
    }
}

/// Reads a corpus file.
///
/// # Errors
///
/// A bad line, or a query listed twice.
pub fn parse(text: &str) -> Result<Vec<Query>, String> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for line in text.lines() {
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let q = Query::parse(line)?;
        if !seen.insert(q.clone()) {
            return Err(format!("{line}: listed twice"));
        }
        out.push(q);
    }
    Ok(out)
}

/// The committed corpus.
pub const CORPUS: &str = include_str!("../../oracle/corpus.txt");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_round_trip() {
        for line in [
            "report",
            "{case,path} Report",
            "{}",
            "{regex} ^a",
            "{ww}",
            "{}  ",
            "{} {x",
        ] {
            let q = Query::parse(line).expect("line");
            assert_eq!(q.line(), line);
        }
        let q = Query::parse("{case, nows} a b").expect("line");
        assert!(q.flags.case && q.flags.ignore_whitespace && !q.flags.path);
        assert_eq!(q.text, "a b");
        assert_eq!(q.flags.ipc(), 0x1 | 0x100);
        assert!(Query::parse("{bogus} x").is_err());
        assert!(Query::parse("{case x").is_err());
    }

    #[test]
    fn the_corpus_parses() {
        let corpus = parse(CORPUS).expect("corpus");
        assert!(corpus.len() >= 500, "{} queries", corpus.len());
        for q in &corpus {
            assert_eq!(Query::parse(&q.line()).expect("line"), *q);
        }
    }
}
