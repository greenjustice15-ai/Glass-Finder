//! Reference evaluator for tests: entry by entry, straight from the resolved
//! tree, with no scan, plan, bitset or parallelism. Text patterns are
//! translated to `regex` patterns over folded text, so the optimised
//! matchers in [`super::text`] are checked against an independent
//! implementation. Shared with the optimised path: the parser, [`resolve`],
//! character folding and the regex fallback rule.
//!
//! [`resolve`]: super::parse::resolve

use super::lex::Kinds;
use super::options::SearchOptions;
use super::parse::{
    KindFilter, Node, NumberProperty, Relation, TextSpec, parse, resolve, resolve_at,
};
use super::plan::{compile_regex, regex_fallback};
use super::text::{Folding, LITERAL_MARK, fold_bytes, fold_char, is_word_char};
use super::value::DatePart;
use super::value::{DateContext, ExtTest, UNKNOWN, dotted_suffix};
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
    regex: HashMap<(String, bool, bool, bool, bool), Option<regex::bytes::Regex>>,
    children: Option<HashMap<u32, Vec<EntryId>>>,
}

impl Cache {
    /// The live children of `id`.
    fn children(&mut self, store: &Store, id: EntryId) -> Vec<EntryId> {
        let map = self.children.get_or_insert_with(|| {
            let mut m: HashMap<u32, Vec<EntryId>> = HashMap::new();
            for e in store.iter() {
                if let Some(p) = store.parent(e) {
                    m.entry(p.as_u32()).or_default().push(e);
                }
            }
            m
        });
        map.get(&id.as_u32()).cloned().unwrap_or_default()
    }

    fn text(&mut self, pattern: &str) -> Option<regex::Regex> {
        self.text
            .entry(pattern.to_owned())
            .or_insert_with(|| regex::Regex::new(pattern).ok())
            .clone()
    }

    fn regex(&mut self, spec: &TextSpec) -> Option<regex::bytes::Regex> {
        self.regex
            .entry((
                spec.text.clone(),
                spec.match_case,
                spec.dot_all,
                spec.multi_line,
                spec.ungreedy,
            ))
            .or_insert_with(|| compile_regex(spec))
            .clone()
    }
}

fn matches(store: &Store, id: EntryId, node: &Node, cache: &mut Cache) -> bool {
    match node {
        Node::All => true,
        Node::Nothing => false,
        Node::Number { property, values } if property.is_derived() => {
            values.contains(derived(store, id, *property, cache).unwrap_or(UNKNOWN))
        }
        Node::Number { property, values } => {
            values.contains(property.get(store, id).unwrap_or(UNKNOWN))
        }
        Node::DatePart {
            property,
            part,
            values,
            zone,
        } => values.contains(date_part(zone, property.get(store, id), *part)),
        Node::Stem(spec) => {
            let name = store.name(id).as_bytes();
            let stem = if store.is_folder(id) {
                name
            } else {
                name.rsplit_once_byte(b'.')
            };
            hay_matches(stem, spec, cache)
        }
        Node::SiblingTemplate {
            kinds,
            template,
            spec,
        } => match store.parent(id) {
            None => false,
            Some(p) => {
                let spec = TextSpec {
                    text: template.expand(store, id, false),
                    ..spec.clone()
                };
                cache.children(store, p).into_iter().any(|c| {
                    c != id
                        && of_kinds(store, *kinds, c)
                        && hay_matches(store.name(c).as_bytes(), &spec, cache)
                })
            }
        },
        Node::Relation { relation, inner } => match relation {
            Relation::Parent => store
                .parent(id)
                .is_some_and(|p| matches(store, p, inner, cache)),
            Relation::Ancestor => {
                let mut p = store.parent(id);
                while let Some(q) = p {
                    if matches(store, q, inner, cache) {
                        return true;
                    }
                    p = store.parent(q);
                }
                false
            }
            Relation::Child => cache
                .children(store, id)
                .into_iter()
                .any(|c| matches(store, c, inner, cache)),
            Relation::Descendant => {
                let mut stack = cache.children(store, id);
                while let Some(c) = stack.pop() {
                    if matches(store, c, inner, cache) {
                        return true;
                    }
                    stack.extend(cache.children(store, c));
                }
                false
            }
            Relation::Sibling => match store.parent(id) {
                None => false,
                Some(p) => cache
                    .children(store, p)
                    .into_iter()
                    .any(|c| c != id && matches(store, c, inner, cache)),
            },
        },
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
    let folding = Folding::new(t.match_case, t.match_diacritics);
    let name = store.name(id).as_bytes();
    if store.is_folder(id) || name.ends_with(b".") {
        return false;
    }
    t.extensions.iter().any(|e| {
        let Some(ext) = dotted_suffix(name, e.matches('.').count()) else {
            return false;
        };
        let hay = fold_bytes(ext, folding);
        let mut re = String::from(r"\A(?s:");
        let mut literal = false;
        for c in e.chars() {
            // An entity-made literal (`&ast:`): the next character as is.
            if c == LITERAL_MARK {
                literal = true;
                continue;
            }
            let wild = t.wildcards && !std::mem::take(&mut literal);
            match c {
                '*' if wild => re.push_str(".*"),
                '?' if wild => re.push('.'),
                c => {
                    for f in fold_char(c, folding) {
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

/// A part of a date, through jiff's calendar.
fn date_part(zone: &jiff::tz::TimeZone, ticks: Option<u64>, part: DatePart) -> u64 {
    let Some(t) = ticks else {
        return UNKNOWN;
    };
    let ns = (i128::from(t) - 116_444_736_000_000_000) * 100;
    let Ok(ts) = jiff::Timestamp::from_nanosecond(ns) else {
        return UNKNOWN;
    };
    let dt = zone.to_datetime(ts);
    let n = |v: i64| v.max(0) as u64;
    match part {
        DatePart::Year => n(i64::from(dt.year())),
        DatePart::Month => n(i64::from(dt.month())),
        DatePart::Day => n(i64::from(dt.day())),
        DatePart::DayOfWeek => n(i64::from(dt.weekday().to_sunday_zero_offset())),
        DatePart::Hour => n(i64::from(dt.hour())),
        DatePart::Time => {
            let secs =
                i64::from(dt.hour()) * 3600 + i64::from(dt.minute()) * 60 + i64::from(dt.second());
            n(secs * 10_000_000 + i64::from(dt.subsec_nanosecond()) / 100)
        }
        DatePart::Date => {
            let since = dt.date().duration_since(jiff::civil::date(1601, 1, 1));
            n(since.as_secs().div_euclid(86_400))
        }
    }
}

/// A derived number, computed the slow way.
fn derived(store: &Store, id: EntryId, property: NumberProperty, cache: &mut Cache) -> Option<u64> {
    let utf16 = |b: &[u8]| String::from_utf8_lossy(b).encode_utf16().count() as u64;
    let kind_ok = |k: Kinds, e: EntryId| match k {
        Kinds::All => true,
        Kinds::Files => !store.is_folder(e),
        Kinds::Folders => store.is_folder(e),
    };
    let frn = |e: EntryId| {
        store
            .mft_record(e)
            .map(|r| u64::from(store.mft_sequence(e).unwrap_or(0)) << 48 | u64::from(r))
    };
    match property {
        NumberProperty::NameLength => Some(utf16_wtf8(store.name(id).as_bytes(), utf16)),
        NumberProperty::PathLength => {
            let mut v = Vec::new();
            store.full_path_into(id, &mut v);
            Some(utf16_wtf8(&v, utf16))
        }
        NumberProperty::Depth => {
            let mut d = 0;
            let mut p = store.parent(id);
            while let Some(q) = p {
                d += 1;
                p = store.parent(q);
            }
            Some(d)
        }
        NumberProperty::ChildCount(k) => store.is_folder(id).then(|| {
            cache
                .children(store, id)
                .into_iter()
                .filter(|&c| kind_ok(k, c))
                .count() as u64
        }),
        NumberProperty::DescendantCount(k) => store.is_folder(id).then(|| {
            let mut n = 0;
            let mut stack = cache.children(store, id);
            while let Some(c) = stack.pop() {
                n += u64::from(kind_ok(k, c));
                stack.extend(cache.children(store, c));
            }
            n
        }),
        NumberProperty::NameBytes => Some(store.name(id).as_bytes().len() as u64),
        NumberProperty::PathBytes => {
            let mut v = Vec::new();
            store.full_path_into(id, &mut v);
            Some(v.len() as u64)
        }
        // The roots are siblings of each other (Everything, M3.2c).
        NumberProperty::SiblingCount(k) => Some(match store.parent(id) {
            Some(p) => cache
                .children(store, p)
                .into_iter()
                .filter(|&c| c != id && kind_ok(k, c))
                .count() as u64,
            None => store.roots().filter(|&c| c != id && kind_ok(k, c)).count() as u64,
        }),
        NumberProperty::FileId => frn(id),
        NumberProperty::ParentFileId => store.parent(id).and_then(frn),
        NumberProperty::Size
        | NumberProperty::DateModified
        | NumberProperty::DateCreated
        | NumberProperty::DateAccessed => property.get(store, id),
    }
}

fn of_kinds(store: &Store, k: Kinds, e: EntryId) -> bool {
    match k {
        Kinds::All => true,
        Kinds::Files => !store.is_folder(e),
        Kinds::Folders => store.is_folder(e),
    }
}

/// UTF-16 length of WTF-8: lone surrogates (3 bytes each, `ED A0..BF ..`)
/// count one unit; the rest is valid UTF-8.
fn utf16_wtf8(b: &[u8], utf16: impl Fn(&[u8]) -> u64) -> u64 {
    let mut n = 0;
    let mut start = 0;
    let mut i = 0;
    while i + 2 < b.len() {
        if b[i] == 0xED && b[i + 1] >= 0xA0 {
            n += utf16(&b[start..i]) + 1;
            i += 3;
            start = i;
        } else {
            i += 1;
        }
    }
    n + utf16(&b[start.min(b.len())..])
}

trait RsplitByte {
    fn rsplit_once_byte(&self, c: u8) -> &[u8];
}

impl RsplitByte for [u8] {
    /// The part before the last `c` (all of it without one).
    fn rsplit_once_byte(&self, c: u8) -> &[u8] {
        self.iter()
            .rposition(|&b| b == c)
            .map_or(self, |i| &self[..i])
    }
}

fn text_matches(store: &Store, id: EntryId, spec: &TextSpec, cache: &mut Cache) -> bool {
    hay_matches(&target(store, id, spec.path), spec, cache)
}

fn hay_matches(target: &[u8], spec: &TextSpec, cache: &mut Cache) -> bool {
    if spec.regex {
        return match cache.regex(spec) {
            Some(re) => re.is_match(target),
            None => hay_matches(target, &regex_fallback(spec), cache),
        };
    }
    let folding = spec.folding();
    let hay = fold_bytes(target, folding);
    let body = pattern_regex(spec, folding);
    let words = spec.words();
    if !words.any() {
        let start = if spec.component_start() {
            r"\A(?s:.*\\)?"
        } else if spec.anchor_start {
            r"\A"
        } else {
            ""
        };
        let re = format!(
            "{start}(?:{body}){}",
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
    let component = spec.component_start();
    bounds.iter().any(|&s| {
        (!spec.anchor_start || s == 0 || (component && hay[..s].ends_with('\\')))
            && (!words.start || edge_ok(s))
            && bounds.iter().filter(|&&e| e >= s).any(|&e| {
                (!spec.anchor_end || e == hay.len())
                    && (!words.end || edge_ok(e))
                    && re.is_match(&hay[s..e])
            })
    })
}

/// The term's text as a regex over folded text: `*` = `[^\\]*` (with
/// `star-all:` any characters), `**` = any characters, `?` = one character
/// but `\`; in the extended set `#` = an ASCII digit and `[..]` a class of
/// folded characters but `\`.
fn pattern_regex(spec: &TextSpec, folding: Folding) -> String {
    let syntax = spec.syntax();
    let lit = |c: char, out: &mut String| {
        for f in fold_char(c, folding) {
            out.push_str(&regex::escape(f.encode_utf8(&mut [0; 4])));
        }
    };
    let mut out = String::new();
    let chars: Vec<char> = spec.text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        i += 1;
        match c {
            LITERAL_MARK => {
                if let Some(&n) = chars.get(i) {
                    lit(n, &mut out);
                    i += 1;
                }
            }
            '*' if syntax.wildcards => {
                let mut run = 1;
                while chars.get(i) == Some(&'*') {
                    i += 1;
                    run += 1;
                }
                let any = run > 1 || syntax.star_all;
                out.push_str(if any { r"(?s:.*)" } else { r"[^\\]*" });
            }
            '?' if syntax.wildcards => out.push_str(r"[^\\]"),
            '#' if syntax.extended => out.push_str("[0-9]"),
            '\\' if syntax.extended => {
                if let Some(&n) = chars.get(i) {
                    lit(n, &mut out);
                    i += 1;
                }
            }
            '[' if syntax.extended => match class_regex(&chars[i..], folding) {
                Some((re, used)) => {
                    out.push_str(&re);
                    i += used;
                }
                None => lit(c, &mut out),
            },
            _ => lit(c, &mut out),
        }
    }
    out
}

/// A `[...]` class (after the `[`) as a regex over folded text, written
/// independently of the pattern compiler: members, `a-z` ranges (ends
/// folded, swapped when reversed), `!` negates, `\` escapes, a leading `]`
/// is a member. `None` without a closing `]` or when every member folds
/// away. Returns the regex and the characters used.
fn class_regex(chars: &[char], folding: Folding) -> Option<(String, usize)> {
    let mut i = 0;
    let negated = chars.first() == Some(&'!');
    if negated {
        i += 1;
    }
    let mut items: Vec<(char, char)> = Vec::new();
    let mut pending: Option<char> = None;
    loop {
        let c = *chars.get(i)?;
        i += 1;
        let member = match c {
            ']' if pending.is_some() || !items.is_empty() => break,
            '\\' => {
                let n = *chars.get(i)?;
                i += 1;
                n
            }
            '-' if pending.is_some() && chars.get(i).is_some_and(|&n| n != ']') => {
                let lo = pending.take()?;
                let mut hi = *chars.get(i)?;
                i += 1;
                if hi == '\\' {
                    hi = *chars.get(i)?;
                    i += 1;
                }
                if let (Some(a), Some(b)) = (
                    fold_char(lo, folding).single(),
                    fold_char(hi, folding).single(),
                ) {
                    items.push((a.min(b), a.max(b)));
                }
                continue;
            }
            c => c,
        };
        if let Some(p) = pending.replace(member)
            && let Some(f) = fold_char(p, folding).single()
        {
            items.push((f, f));
        }
    }
    if let Some(p) = pending
        && let Some(f) = fold_char(p, folding).single()
    {
        items.push((f, f));
    }
    if items.is_empty() {
        return None;
    }
    let mut re = String::from(if negated { "[^\\\\" } else { "[" });
    for (a, b) in items {
        re.push_str(&format!("\\x{{{:X}}}-\\x{{{:X}}}", a as u32, b as u32));
    }
    re.push_str(if negated { "]" } else { "&&[^\\\\]]" });
    Some((re, i))
}
