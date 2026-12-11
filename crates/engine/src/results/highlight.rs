//! Highlighting of matched text in the visible rows (M1.4, PARITY HL-001).
//!
//! A [`Highlighter`] is made once per query from its resolved terms and
//! applied to the rows a window shows. It marks, in the name column and the
//! path column:
//!
//! - every occurrence of the literal text of each term that is not under a
//!   NOT (with the term's case and diacritic folding; for a wildcard term,
//!   each literal piece between the wildcards; anchored and whole-word terms
//!   only where the anchor or the word rule allows);
//! - every match of a `regex:` term (HL-004 for regex; an invalid pattern is
//!   literal text, as in the search, D-026).
//!
//! Name terms mark the name; path terms (`path:`, or text with `\`) are
//! matched against the full path and marked in both columns. Ranges are in
//! UTF-16 code units of the shown strings (what the UI slices), sorted and
//! merged. A term with `no-highlight:` (HL-003) marks nothing. With
//! punctuation or white space ignored, a mark spans the source text from the
//! first to the last character the match used. `stem:` terms mark the name
//! (HL-004). [`Highlighter::filename_only`] marks path terms in the name
//! column only (HL-002), and only the first [`MAX_HIGHLIGHT`] UTF-16 units of
//! a string are marked. [`markup`] writes ranges as Everything's IPC and SDK
//! do (HL-005).

use crate::query::Query;
use crate::query::parse::{Node, TextSpec};
use crate::query::text::{Folding, Token, Words, fold_char, word_edge_ok};

/// A highlighted range: start and end in UTF-16 code units.
pub type Range16 = [u32; 2];

/// Marks end at this many UTF-16 units of a string (Everything's maximum
/// highlight length, HL-002).
pub const MAX_HIGHLIGHT: u32 = 4096;

/// How one term marks text.
#[derive(Clone, Debug)]
enum Marker {
    /// Folded literal pieces; anchors apply to the first and last piece.
    Pieces {
        pieces: Vec<Vec<u8>>,
        folding: Folding,
        anchor_start: bool,
        anchor_end: bool,
        words: Words,
    },
    Regex(regex::bytes::Regex),
}

#[derive(Clone, Debug)]
struct Term {
    path: bool,
    marker: Marker,
}

/// Highlights the terms of one query in rows. See the module docs.
#[derive(Clone, Debug, Default)]
pub struct Highlighter {
    terms: Vec<Term>,
    filename_only: bool,
}

impl Highlighter {
    /// The highlighter for `query`; empty when the query has no text terms
    /// outside a NOT.
    pub fn new(query: &Query) -> Self {
        let mut terms = Vec::new();
        collect(query.highlight_node(), &mut terms);
        Self {
            terms,
            filename_only: false,
        }
    }

    /// Options > View > "Highlight filename only" (HL-002): path terms mark
    /// only the name column.
    #[must_use]
    pub fn filename_only(mut self, on: bool) -> Self {
        self.filename_only = on;
        self
    }

    /// True if it never marks anything.
    pub fn is_empty(&self) -> bool {
        self.terms.is_empty()
    }

    /// The ranges to mark in `name` and in `path` (the folder the entry is
    /// in, empty for a root), as shown in the list.
    pub fn highlight(&self, name: &str, path: &str) -> (Vec<Range16>, Vec<Range16>) {
        let mut in_name = Vec::new();
        let mut in_path = Vec::new();
        if self.terms.is_empty() {
            return (in_name, in_path);
        }
        let name_text = Shown::new(name);
        let full;
        let full_text = if self.terms.iter().any(|t| t.path) {
            full = if path.is_empty() {
                name.to_owned()
            } else {
                format!("{path}\\{name}")
            };
            Some(Shown::new(&full))
        } else {
            None
        };
        // UTF-16 length of the path part and of the separator.
        let path16 = if path.is_empty() {
            0
        } else {
            path.encode_utf16().count() as u32 + 1
        };
        for term in &self.terms {
            match (term.path, &full_text) {
                (true, Some(full)) => {
                    for [s, e] in full.ranges(&term.marker) {
                        if s < path16.saturating_sub(1) && !self.filename_only {
                            in_path.push([s, e.min(path16 - 1)]);
                        }
                        if e > path16 {
                            in_name.push([s.max(path16) - path16, e - path16]);
                        }
                    }
                }
                _ => in_name.extend(name_text.ranges(&term.marker)),
            }
        }
        (merge(in_name), merge(in_path))
    }
}

/// `text` with the `ranges` marked as Everything's IPC and SDK mark them
/// (HL-005): each range between `*` characters, and a literal `*` doubled.
pub fn markup(text: &str, ranges: &[Range16]) -> String {
    let mut out = String::with_capacity(text.len() + 2 * ranges.len());
    let mut at = 0u32;
    let mut i = 0;
    let mut open = false;
    for c in text.chars() {
        if open && at >= ranges[i][1] {
            out.push('*');
            open = false;
            i += 1;
        }
        while !open && i < ranges.len() && ranges[i][1] <= at {
            i += 1;
        }
        if !open && i < ranges.len() && at >= ranges[i][0] {
            out.push('*');
            open = true;
        }
        if c == '*' {
            out.push_str("**");
        } else {
            out.push(c);
        }
        at += c.len_utf16() as u32;
    }
    if open {
        out.push('*');
    }
    out
}

fn collect(node: &Node, out: &mut Vec<Term>) {
    match node {
        Node::Text(spec) if spec.no_highlight => {}
        Node::Text(spec) => out.push(term(spec)),
        Node::Stem(spec) if !spec.no_highlight => {
            let mut t = term(spec);
            t.path = false;
            out.push(t);
        }
        Node::And(items) | Node::Or(items) => {
            for n in items {
                collect(n, out);
            }
        }
        Node::Not(_)
        | Node::All
        | Node::Nothing
        | Node::Kind(_)
        | Node::Drive(_)
        | Node::Number { .. }
        | Node::Attributes(_)
        | Node::Extension(_)
        | Node::Stem(_)
        | Node::DatePart { .. }
        | Node::Relation { .. }
        | Node::SiblingTemplate { .. } => {}
    }
}

fn term(spec: &TextSpec) -> Term {
    if spec.regex
        && let Some(regex) = crate::query::plan::compile_regex(spec)
    {
        return Term {
            path: spec.path,
            marker: Marker::Regex(regex),
        };
    }
    let spec = if spec.regex {
        crate::query::plan::regex_fallback(spec)
    } else {
        spec.clone()
    };
    let folding = spec.folding();
    let pattern = spec.pattern();
    let tokens = pattern.tokens();
    let first_lit = matches!(tokens.first(), Some(Token::Lit(_)));
    let last_lit = matches!(tokens.last(), Some(Token::Lit(_)));
    let pieces: Vec<Vec<u8>> = tokens
        .iter()
        .filter_map(|t| match t {
            Token::Lit(l) if !l.is_empty() => Some(l.clone()),
            _ => None,
        })
        .collect();
    Term {
        path: spec.path || spec.text.contains('\\'),
        marker: Marker::Pieces {
            pieces,
            folding,
            anchor_start: spec.anchor_start && first_lit,
            anchor_end: spec.anchor_end && last_lit,
            words: spec.words(),
        },
    }
}

/// A shown string with its UTF-16 offsets per byte.
struct Shown<'a> {
    text: &'a str,
    /// UTF-16 offset of each byte's character, plus one entry for the end.
    utf16: Vec<u32>,
}

impl<'a> Shown<'a> {
    fn new(text: &'a str) -> Self {
        let mut utf16 = Vec::with_capacity(text.len() + 1);
        let mut at = 0u32;
        for c in text.chars() {
            for _ in 0..c.len_utf8() {
                utf16.push(at);
            }
            at += c.len_utf16() as u32;
        }
        utf16.push(at);
        Self { text, utf16 }
    }

    /// UTF-16 range of the bytes `s..e` (on character boundaries).
    fn range(&self, s: usize, e: usize) -> Range16 {
        [self.utf16[s], self.utf16[e]]
    }

    fn ranges(&self, marker: &Marker) -> Vec<Range16> {
        match marker {
            Marker::Regex(re) => re
                .find_iter(self.text.as_bytes())
                .filter(|m| !m.is_empty())
                .map(|m| self.range(m.start(), m.end()))
                .collect(),
            Marker::Pieces {
                pieces,
                folding,
                anchor_start,
                anchor_end,
                words,
            } => self.pieces(pieces, *folding, *anchor_start, *anchor_end, *words),
        }
    }

    fn pieces(
        &self,
        pieces: &[Vec<u8>],
        folding: Folding,
        anchor_start: bool,
        anchor_end: bool,
        words: Words,
    ) -> Vec<Range16> {
        // Fold the text, remembering where each folded character came from.
        let mut folded: Vec<u8> = Vec::with_capacity(self.text.len());
        let mut from: Vec<usize> = Vec::with_capacity(self.text.len() + 1);
        let mut buf = [0u8; 4];
        for (i, c) in self.text.char_indices() {
            for f in fold_char(c, folding) {
                for &b in f.encode_utf8(&mut buf).as_bytes() {
                    folded.push(b);
                    from.push(i);
                }
            }
        }
        // The source byte just after the folded character ending at `j`
        // (`j > 0`): characters folded away after it are not part of it.
        let end_of = |j: usize| -> usize {
            let s = from[j - 1];
            s + self.text[s..].chars().next().map_or(0, char::len_utf8)
        };
        let last = pieces.len().saturating_sub(1);
        let mut out = Vec::new();
        for (k, piece) in pieces.iter().enumerate() {
            for p in memchr::memmem::find_iter(&folded, piece) {
                let q = p + piece.len();
                if (anchor_start && k == 0 && p != 0)
                    || (anchor_end && k == last && q != folded.len())
                    || (words.start && !word_edge_ok(&folded, p))
                    || (words.end && !word_edge_ok(&folded, q))
                    || (p < folded.len() && folded[p] & 0xC0 == 0x80)
                {
                    continue;
                }
                out.push(self.range(from[p], end_of(q)));
            }
        }
        out
    }
}

/// Sorts ranges and merges overlapping or touching ones.
fn merge(mut ranges: Vec<Range16>) -> Vec<Range16> {
    for r in &mut ranges {
        r[1] = r[1].min(MAX_HIGHLIGHT);
    }
    ranges.retain(|r| r[0] < r[1]);
    ranges.sort_unstable();
    let mut out: Vec<Range16> = Vec::with_capacity(ranges.len());
    for r in ranges {
        match out.last_mut() {
            Some(last) if r[0] <= last[1] => last[1] = last[1].max(r[1]),
            _ => out.push(r),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::query::SearchOptions;

    fn hl(query: &str, name: &str, path: &str) -> (Vec<Range16>, Vec<Range16>) {
        Highlighter::new(&Query::parse(query, &SearchOptions::default())).highlight(name, path)
    }

    #[test]
    fn plain_terms_mark_every_occurrence_ignoring_case() {
        assert_eq!(hl("rep", "Report rep.txt", "C:\\x").0, [[0, 3], [7, 10]]);
        assert_eq!(
            hl("rep", "Report rep.txt", "C:\\x").1,
            Vec::<Range16>::new()
        );
        assert_eq!(hl("a b", "abc", "").0, [[0, 2]]);
    }

    #[test]
    fn negated_terms_and_filters_mark_nothing() {
        assert!(hl("!rep", "report", "").0.is_empty());
        assert!(hl("file: c:", "c.txt", "C:").0.is_empty());
        assert!(Highlighter::new(&Query::parse("", &SearchOptions::default())).is_empty());
    }

    #[test]
    fn wildcards_mark_their_literal_pieces() {
        assert_eq!(hl("*.mp3", "song.mp3.mp3", "").0, [[8, 12]]);
        assert_eq!(hl("a*z", "abcz", "").0, [[0, 1], [3, 4]]);
    }

    #[test]
    fn whole_words_and_case() {
        assert_eq!(hl("ww:cat", "cat category cat", "").0, [[0, 3], [13, 16]]);
        assert_eq!(hl("case:Rep", "rep Rep", "").0, [[4, 7]]);
    }

    #[test]
    fn diacritics_fold_and_ranges_count_utf16() {
        // é is one UTF-16 unit, 😀 two.
        assert_eq!(hl("cafe", "Café", "").0, [[0, 4]]);
        assert_eq!(hl("x", "😀x", "").0, [[2, 3]]);
    }

    #[test]
    fn path_terms_mark_path_and_name() {
        let (name, path) = hl("\\src\\main", "main.rs", "C:\\p\\src");
        assert_eq!(path, [[4, 8]]);
        assert_eq!(name, [[0, 4]]);
        let (name, path) = hl("path:p", "p.txt", "C:\\p");
        assert_eq!(path, [[3, 4]]);
        assert_eq!(name, [[0, 1]]);
    }

    #[test]
    fn regex_matches_are_marked() {
        assert_eq!(hl("regex:^re.o", "report", "").0, [[0, 4]]);
        // An invalid pattern is literal text.
        assert_eq!(hl("regex:a(", "xa(", "").0, [[1, 3]]);
    }

    #[test]
    fn filename_only_keeps_path_terms_out_of_the_path_column() {
        let q = Query::parse("\\src\\main", &SearchOptions::default());
        let (name, path) = Highlighter::new(&q)
            .filename_only(true)
            .highlight("main.rs", "C:\\p\\src");
        assert_eq!(name, [[0, 4]]);
        assert!(path.is_empty());
    }

    #[test]
    fn marks_stop_at_the_maximum_length() {
        let long = format!("{}x", "a".repeat(5000));
        assert!(hl("x", &long, "").0.is_empty());
        assert_eq!(hl("a", &long, "").0, [[0, MAX_HIGHLIGHT]]);
    }

    #[test]
    fn stem_terms_mark_the_name() {
        assert_eq!(hl("stem:rep", "report.rep", "").0, [[0, 3], [7, 10]]);
        assert!(hl("no-highlight:stem:rep", "report", "").0.is_empty());
    }

    #[test]
    fn markup_stars_ranges_and_doubles_literal_stars() {
        assert_eq!(markup("report.pdf", &[[0, 3]]), "*rep*ort.pdf");
        assert_eq!(markup("a*b", &[]), "a**b");
        assert_eq!(markup("a*b", &[[1, 2]]), "a****b");
        assert_eq!(markup("abcd", &[[0, 1], [2, 4]]), "*a*b*cd*");
        assert_eq!(markup("😀x", &[[2, 3]]), "😀*x*");
        assert_eq!(markup("ab", &[[1, 1], [1, 2]]), "a*b*");
    }
}
