//! Reference evaluator for tests: entry by entry, straight from the resolved
//! tree, with no scan, plan, bitset or parallelism. Text patterns are
//! translated to `regex` patterns over folded text, so the optimised
//! matchers in [`super::text`] are checked against an independent
//! implementation. Shared with the optimised path: the parser, [`resolve`],
//! character folding and the regex fallback rule.
//!
//! [`resolve`]: super::parse::resolve

use super::options::SearchOptions;
use super::parse::{KindFilter, Node, TextSpec, parse, resolve, resolve_at};
use super::plan::{compile_regex, regex_fallback};
use super::text::{Folding, fold_bytes, fold_char, is_word_char};
use super::value::{DateContext, ExtTest, UNKNOWN, extension_of};
use crate::index::store::{EntryId, Store};
use std::collections::HashMap;

/// Ids of the live entries matching `text`, ascending.
pub fn evaluate(store: &Store, text: &str, options: &SearchOptions) -> Vec<u32> {
    evaluate_node(store, &resolve(&parse(text, options), options))
}

/// [`evaluate`] with dates read against `dates`.
pub fn evaluate_at(
    store: &Store,
    text: &str,
    options: &SearchOptions,
    dates: &DateContext,
) -> Vec<u32> {
    evaluate_node(store, &resolve_at(&parse(text, options), options, dates))
}

/// Ids of the live entries matching a resolved tree, ascending.
pub fn evaluate_node(store: &Store, node: &Node) -> Vec<u32> {
    let mut cache = Cache::default();
    store
        .iter()
        .filter(|&id| matches(store, id, node, &mut cache))
        .map(EntryId::as_u32)
        .collect()
}

/// Compiled regexes of one evaluation (compiling per entry is slow).
#[derive(Default)]
struct Cache {
    text: HashMap<String, Option<regex::Regex>>,
    regex: HashMap<(String, bool), Option<regex::bytes::Regex>>,
}

impl Cache {
    fn text(&mut self, pattern: &str) -> Option<regex::Regex> {
        self.text
            .entry(pattern.to_owned())
            .or_insert_with(|| regex::Regex::new(pattern).ok())
            .clone()
    }

    fn regex(&mut self, spec: &TextSpec) -> Option<regex::bytes::Regex> {
        self.regex
            .entry((spec.text.clone(), spec.match_case))
            .or_insert_with(|| compile_regex(spec))
            .clone()
    }
}

fn matches(store: &Store, id: EntryId, node: &Node, cache: &mut Cache) -> bool {
    match node {
        Node::All => true,
        Node::Nothing => false,
        Node::Number { property, values } => {
            values.contains(property.get(store, id).unwrap_or(UNKNOWN))
        }
        Node::Attributes(t) => t.matches(store.attributes(id)),
        Node::Extension(t) => ext_matches(store, id, t, cache),
        Node::Kind(KindFilter::Files) => !store.is_folder(id),
        Node::Kind(KindFilter::Folders) => store.is_folder(id),
        Node::Drive(c) => {
            let mut root = id;
            while let Some(p) = store.parent(root) {
                root = p;
            }
            let name = store.name(root).as_bytes();
            name.len() == 2 && name[0].eq_ignore_ascii_case(&(*c as u8)) && name[1] == b':'
        }
        Node::Text(spec) => text_matches(store, id, spec, cache),
        Node::Not(x) => !matches(store, id, x, cache),
        Node::And(xs) => xs.iter().all(|x| matches(store, id, x, cache)),
        Node::Or(xs) => xs.iter().any(|x| matches(store, id, x, cache)),
    }
}

/// `ext:` as a regex over the folded extension (folders have none).
fn ext_matches(store: &Store, id: EntryId, t: &ExtTest, cache: &mut Cache) -> bool {
    let folding = Folding {
        match_case: t.match_case,
        match_diacritics: t.match_diacritics,
    };
    let ext = if store.is_folder(id) {
        &[][..]
    } else {
        extension_of(store.name(id).as_bytes())
    };
    let hay = fold_bytes(ext, folding);
    t.extensions.iter().any(|e| {
        let mut re = String::from(r"\A(?s:");
        for c in e.chars() {
            match c {
                '*' if t.wildcards => re.push_str(".*"),
                '?' if t.wildcards => re.push('.'),
                c => {
                    if let Some(f) = fold_char(c, folding) {
                        re.push_str(&regex::escape(f.encode_utf8(&mut [0; 4])));
                    }
                }
            }
        }
        re.push_str(r")\z");
        cache.text(&re).is_some_and(|r| r.is_match(&hay))
    })
}

fn target(store: &Store, id: EntryId, path: bool) -> Vec<u8> {
    if path {
        let mut v = Vec::new();
        store.full_path_into(id, &mut v);
        v
    } else {
        store.name(id).as_bytes().to_vec()
    }
}

fn text_matches(store: &Store, id: EntryId, spec: &TextSpec, cache: &mut Cache) -> bool {
    if spec.regex {
        return match cache.regex(spec) {
            Some(re) => re.is_match(&target(store, id, spec.path)),
            None => text_matches(store, id, &regex_fallback(spec), cache),
        };
    }
    let folding = Folding {
        match_case: spec.match_case,
        match_diacritics: spec.match_diacritics,
    };
    let hay = fold_bytes(&target(store, id, spec.path), folding);
    let body = pattern_regex(spec, folding);
    if !spec.whole_words {
        let re = format!(
            "{}(?:{body}){}",
            if spec.anchor_start { r"\A" } else { "" },
            if spec.anchor_end { r"\z" } else { "" }
        );
        return cache.text(&re).is_some_and(|r| r.is_match(&hay));
    }
    // Whole words: try every slice whose edges no word runs across.
    let Some(re) = cache.text(&format!(r"\A(?:{body})\z")) else {
        return false;
    };
    let bounds: Vec<usize> = hay
        .char_indices()
        .map(|(i, _)| i)
        .chain(std::iter::once(hay.len()))
        .collect();
    let edge_ok = |i: usize| {
        !(hay[..i].chars().next_back().is_some_and(is_word_char)
            && hay[i..].chars().next().is_some_and(is_word_char))
    };
    bounds.iter().any(|&s| {
        (!spec.anchor_start || s == 0)
            && edge_ok(s)
            && bounds.iter().filter(|&&e| e >= s).any(|&e| {
                (!spec.anchor_end || e == hay.len()) && edge_ok(e) && re.is_match(&hay[s..e])
            })
    })
}

/// The term's text as a regex over folded text: `*` = `[^\\]*`, `**` = any
/// characters, `?` = one character but `\`.
fn pattern_regex(spec: &TextSpec, folding: Folding) -> String {
    let mut out = String::new();
    let mut chars = spec.text.chars().peekable();
    while let Some(c) = chars.next() {
        if spec.wildcards && c == '*' {
            let mut run = 1;
            while chars.peek() == Some(&'*') {
                chars.next();
                run += 1;
            }
            out.push_str(if run == 1 { r"[^\\]*" } else { r"(?s:.*)" });
        } else if spec.wildcards && c == '?' {
            out.push_str(r"[^\\]");
        } else if let Some(f) = fold_char(c, folding) {
            out.push_str(&regex::escape(f.encode_utf8(&mut [0; 4])));
        }
    }
    out
}
