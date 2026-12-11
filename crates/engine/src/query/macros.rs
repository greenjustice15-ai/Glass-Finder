//! User macros (FLT-002, FLT-004, BM-003, SYN-017, D-051).
//!
//! A macro is a name that stands for search text: filters and bookmarks with
//! a macro name, and the entries of `Macros.csv`. Expansion is textual and
//! happens before parsing: `name:value` becomes `<search>` with `$param:`
//! replaced by `value`, or `<search value>` when the search has no
//! `$param:` (a value narrows the macro's results, as with the built-in
//! `audio:song`). The term's modifiers stay in front of the group
//! (`case:mymacro:` = `case:<...>`).
//!
//! - User macros win over functions and the built-in macros of the same name;
//!   `::name:` forces the built-in meaning (SYN-017), and the `::` is
//!   removed. Modifiers cannot be redefined: `case:` is always the modifier.
//! - Expanded text is expanded again (macros may use macros), but a macro
//!   never expands inside its own expansion, and nesting stops at 8 levels.
//! - Nothing is expanded inside quotes, in the text of a `regex:` term, or
//!   after a `*` modifier (`regex*:`), whose rest is literal (SYN-016).

use super::lex::{is_space, lookup_modifier, normalize_name};
use std::borrow::Cow;
use std::collections::HashMap;

/// Deepest expansion of macros inside macros.
const MAX_DEPTH: usize = 8;

/// A table of macros by name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Macros {
    map: HashMap<String, String>,
}

impl Macros {
    /// An empty table.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a macro; names ignore case and dashes. A name that is empty or
    /// contains white space, `:`, `"`, `<`, `>` or `|` is ignored, as is a
    /// modifier's name. The first definition of a name wins.
    pub fn insert(&mut self, name: &str, search: &str) {
        let name = name.trim();
        let name = name.strip_suffix(':').unwrap_or(name);
        if name.is_empty()
            || name
                .chars()
                .any(|c| is_space(c) || matches!(c, ':' | '"' | '<' | '>' | '|'))
            || lookup_modifier(name).is_some()
        {
            return;
        }
        self.map
            .entry(normalize_name(name))
            .or_insert_with(|| search.to_owned());
    }

    /// No macros.
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// The search text of macro `name`.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.map.get(&normalize_name(name)).map(String::as_str)
    }

    /// `text` with every macro expanded and `::` removed before built-in
    /// names. Borrowed when there is nothing to change.
    pub fn expand<'a>(&self, text: &'a str) -> Cow<'a, str> {
        if self.map.is_empty() && !text.contains("::") {
            return Cow::Borrowed(text);
        }
        let out = self.expand_in(text, &mut Vec::new());
        if out == text {
            Cow::Borrowed(text)
        } else {
            Cow::Owned(out)
        }
    }

    fn expand_in(&self, text: &str, active: &mut Vec<String>) -> String {
        let chars: Vec<char> = text.chars().collect();
        let mut out = String::with_capacity(text.len());
        let mut i = 0;
        let mut at_term_start = true;
        while i < chars.len() {
            let c = chars[i];
            if c == '"' {
                // Quoted text is copied as it is.
                out.push(c);
                i += 1;
                while i < chars.len() {
                    out.push(chars[i]);
                    i += 1;
                    if chars[i - 1] == '"' {
                        break;
                    }
                }
                at_term_start = false;
                continue;
            }
            if is_space(c) || matches!(c, '|' | '<' | '>' | '!') {
                out.push(c);
                i += 1;
                at_term_start = true;
                continue;
            }
            if !at_term_start {
                out.push(c);
                i += 1;
                continue;
            }
            at_term_start = false;
            match self.term(&chars, i, active) {
                Step::Copy(end) => {
                    out.extend(&chars[i..end]);
                    i = end;
                }
                Step::Replace { end, with } => {
                    out.push_str(&with);
                    i = end;
                }
                Step::RestLiteral => {
                    out.extend(&chars[i..]);
                    break;
                }
            }
        }
        out
    }

    /// Reads the term starting at `start`: its modifier chain, then a macro
    /// or a `::` built-in name.
    fn term(&self, chars: &[char], start: usize, active: &mut Vec<String>) -> Step {
        let mut i = start;
        let mut prefix = String::new();
        loop {
            if chars.get(i) == Some(&':') && chars.get(i + 1) == Some(&':') {
                // `::name:`: the built-in meaning; drop the `::`.
                let end = name_end(chars, i + 2);
                if end > i + 2 && chars.get(end) == Some(&':') {
                    let mut with = prefix.clone();
                    with.extend(&chars[i + 2..=end]);
                    return Step::Replace { end: end + 1, with };
                }
                return Step::Copy(i);
            }
            let end = name_end(chars, i);
            if end == i || chars.get(end) != Some(&':') {
                return Step::Copy(i.max(start));
            }
            let name: String = chars[i..end].iter().collect();
            let (bare, star) = match name.strip_suffix('*') {
                Some(b) => (b.to_owned(), true),
                None => (name.clone(), false),
            };
            let bare = bare.strip_prefix('?').unwrap_or(&bare).to_owned();
            if let Some(m) = lookup_modifier(&bare) {
                if star {
                    return Step::RestLiteral;
                }
                prefix.extend(&chars[i..=end]);
                i = end + 1;
                if m.kind == super::lex::ModifierKind::Regex && m.on {
                    // The pattern is not expanded.
                    return Step::Copy(i);
                }
                continue;
            }
            let key = normalize_name(&bare);
            let Some(search) = self.map.get(&key).filter(|_| !active.contains(&key)) else {
                return Step::Copy(i);
            };
            if active.len() >= MAX_DEPTH {
                return Step::Copy(i);
            }
            let (value, value_end) = read_value(chars, end + 1);
            let body = substitute(search, &value);
            active.push(key);
            let expanded = self.expand_in(&body, active);
            active.pop();
            let mut with = prefix;
            with.push('<');
            with.push_str(&expanded);
            with.push('>');
            return Step::Replace {
                end: value_end,
                with,
            };
        }
    }
}

enum Step {
    /// Copy up to here and go on character by character.
    Copy(usize),
    /// Replace the term up to `end` with `with`.
    Replace { end: usize, with: String },
    /// The rest of the text is literal.
    RestLiteral,
}

/// The end of a name starting at `i`: up to `:`, white space, a quote or an
/// operator character.
fn name_end(chars: &[char], i: usize) -> usize {
    let mut j = i;
    while j < chars.len() && j - i <= 64 {
        let c = chars[j];
        if c == ':' || c == '"' || c == '|' || c == '<' || c == '>' || is_space(c) {
            break;
        }
        j += 1;
    }
    j
}

/// A macro's value at `i`: a `< >` group (kept with its brackets), or text
/// up to unquoted white space, `|` or `>` (quotes kept).
fn read_value(chars: &[char], i: usize) -> (String, usize) {
    let mut j = i;
    let mut depth = 0usize;
    let mut quoted = false;
    while j < chars.len() {
        let c = chars[j];
        if c == '"' {
            quoted = !quoted;
        } else if !quoted {
            if c == '<' {
                depth += 1;
            } else if c == '>' {
                if depth == 0 {
                    break;
                }
                depth -= 1;
            } else if depth == 0 && (is_space(c) || c == '|') {
                break;
            }
        }
        j += 1;
    }
    (chars[i..j].iter().collect(), j)
}

/// The macro's search with `$param:` (any case) replaced by `value`; without
/// `$param:` a non-empty value is added as one more AND term.
fn substitute(search: &str, value: &str) -> String {
    const PARAM: &str = "$param:";
    let lower = search.to_ascii_lowercase();
    if !lower.contains(PARAM) {
        return if value.is_empty() {
            search.to_owned()
        } else {
            format!("<{search}> {value}")
        };
    }
    let mut out = String::with_capacity(search.len() + value.len());
    let mut rest = 0;
    for (pos, _) in lower.match_indices(PARAM) {
        out.push_str(&search[rest..pos]);
        out.push_str(value);
        rest = pos + PARAM.len();
    }
    out.push_str(&search[rest..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table() -> Macros {
        let mut m = Macros::new();
        m.insert("pics", "ext:jpg;png");
        m.insert("my-docs", "path:\"c:\\users\\me\\documents\"");
        m.insert("big", "size:>$param:mb");
        m.insert("nest", "pics: big:5");
        m.insert("loop", "loop: x");
        m.insert("audio", "ext:flac");
        m.insert("case", "ignored");
        m
    }

    fn ex(text: &str) -> String {
        table().expand(text).into_owned()
    }

    #[test]
    fn plain_macros_become_groups() {
        assert_eq!(ex("pics:"), "<ext:jpg;png>");
        assert_eq!(ex("holiday pics:"), "holiday <ext:jpg;png>");
        assert_eq!(ex("PICS:"), "<ext:jpg;png>");
        assert_eq!(
            ex("mydocs: report"),
            "<path:\"c:\\users\\me\\documents\"> report"
        );
        assert_eq!(ex("!pics:"), "!<ext:jpg;png>");
        assert_eq!(ex("<a|pics:>"), "<a|<ext:jpg;png>>");
    }

    #[test]
    fn values_narrow_or_replace_param() {
        assert_eq!(ex("pics:beach"), "<<ext:jpg;png> beach>");
        assert_eq!(ex("big:10"), "<size:>10mb>");
        assert_eq!(ex("big:10 x"), "<size:>10mb> x");
        assert_eq!(ex("pics:<a|b>"), "<<ext:jpg;png> <a|b>>");
    }

    #[test]
    fn modifiers_stay_in_front() {
        assert_eq!(ex("case:pics:"), "case:<ext:jpg;png>");
        assert_eq!(ex("?case: pics:"), "?case: <ext:jpg;png>");
        assert_eq!(ex("case:x"), "case:x");
    }

    #[test]
    fn nesting_and_recursion() {
        assert_eq!(ex("nest:"), "<<ext:jpg;png> <size:>5mb>>");
        assert_eq!(ex("loop:"), "<loop: x>");
    }

    #[test]
    fn builtin_prefix_and_shadowing() {
        assert_eq!(ex("audio:"), "<ext:flac>");
        assert_eq!(ex("::audio:"), "audio:");
        assert_eq!(ex("::audio:song"), "audio:song");
        assert_eq!(ex("case:::audio:"), "case:audio:");
        assert_eq!(ex("::x"), "::x");
        // Modifiers cannot be redefined.
        assert_eq!(table().get("case"), None);
    }

    #[test]
    fn literal_places_are_left_alone() {
        assert_eq!(ex("\"pics:\""), "\"pics:\"");
        assert_eq!(ex("regex:pics:"), "regex:pics:");
        assert_eq!(ex("regex*:a pics:"), "regex*:a pics:");
        assert_eq!(ex("xpics:"), "xpics:");
        assert_eq!(ex("ext:pics:"), "ext:pics:");
    }

    #[test]
    fn nothing_to_do_borrows() {
        assert!(matches!(table().expand("report"), Cow::Borrowed(_)));
        assert!(matches!(Macros::new().expand("pics:"), Cow::Borrowed(_)));
    }
}
