//! Resolved query ([`Node`]) to an evaluation plan: compiled matchers, a cost
//! class per node, AND children cheapest first, and the per-query passes path
//! terms need before the parallel phase (ARCHITECTURE 3.3).
//!
//! Cost classes, cheapest first: flag tests, name matching (plain substrings
//! before wildcards and anchored terms), path matching, regex. An AND
//! evaluates its children in that order, each over the survivors of the ones
//! before, so a slow node only sees what the cheap ones let through.
//!
//! Path terms:
//!
//! - **Plain substring without `\`** (`path:foo`) and **drive terms** (`d:`):
//!   a seed per entry (its name contains the text; it is the drive's root),
//!   then one pass over the folders in parent order marks every folder whose
//!   path contains a seed ([`Prep::PathFlag`]). An entry matches if it is a
//!   seed or its parent is marked.
//! - **Plain substring with 1 to 6 `\`** (`\windows\system32`): the needle
//!   splits into segments `s0\s1\...\sk`; a folder pass in parent order keeps,
//!   per folder, which prefixes `s0\..\st` its path ends with and whether it
//!   contains the whole needle ([`Prep::PathSeq`], [`SeqTerm`]). Files then
//!   test only their own name against `sk`.
//! - **Anything else on the path** (wildcards, anchors, whole words, regex):
//!   the full path is built per candidate. Wildcard terms anchored at the end
//!   first filter on the name with the pattern's last `\`-segment.

use super::parse::{KindFilter, Node, NumberProperty, Relation, TextSpec};
use super::text::{Folding, Pattern, Token, fold_str};
use super::value::{AttrTest, DatePart, ExtTest, LocalOffsets, ValueSet, extension_of};
use crate::index::store::flags;
use memchr::memmem;
use std::sync::Arc;

/// Most `\` in a plain path needle for the folder-state pass; more use the
/// generic path matcher.
pub(crate) const MAX_SEQ_SEPARATORS: usize = 6;

/// A plan: the node tree and the per-query passes it refers to.
#[derive(Clone, Debug)]
pub(crate) struct Plan {
    pub root: PNode,
    pub preps: Vec<Prep>,
}

/// A plan node.
#[derive(Clone, Debug)]
pub(crate) enum PNode {
    All,
    /// No entry.
    Nothing,
    /// A number column within a value set.
    Number {
        property: NumberProperty,
        values: Arc<ValueSet>,
    },
    /// `attrib:`.
    Attributes(Arc<AttrTest>),
    /// `ext:`: files whose extension matches one of the patterns.
    Extension(Arc<ExtMatcher>),
    /// A part of a date column (`dmyear:` ...).
    DatePart {
        property: NumberProperty,
        part: DatePart,
        values: Arc<ValueSet>,
        offsets: Arc<LocalOffsets>,
    },
    /// `stem:`: a matcher on the name without its extension.
    Stem(Arc<StemTerm>),
    /// The bitset a [`Prep::Relation`] pass computed.
    Bits(usize),
    /// A derived number ([`Prep::Derived`]) within a value set.
    Derived {
        prep: usize,
        values: Arc<ValueSet>,
    },
    /// `flags & mask == value`.
    Flags {
        mask: u16,
        value: u16,
    },
    Name(Arc<NameTerm>),
    Regex(Arc<RegexTerm>),
    /// Index into [`Plan::preps`], a [`Prep::PathFlag`].
    PathFlag(usize),
    /// Index into [`Plan::preps`], a [`Prep::PathSeq`].
    PathSeq(usize),
    PathGeneric(Arc<PathTerm>),
    Not(Box<PNode>),
    And(Vec<PNode>),
    Or(Vec<PNode>),
}

/// A per-query pass that runs before the parallel phase.
#[derive(Clone, Debug)]
pub(crate) enum Prep {
    PathFlag(Seed),
    PathSeq(Arc<SeqTerm>),
    /// Entries related to the matches of a plan (evaluated over the whole
    /// store first; it may use earlier passes).
    Relation {
        relation: Relation,
        inner: Box<PNode>,
    },
    /// A derived number per entry.
    Derived(NumberProperty),
}

/// What seeds a [`Prep::PathFlag`] pass.
#[derive(Clone, Debug)]
pub(crate) enum Seed {
    /// Entries whose name matches.
    Name(Arc<NameTerm>),
    /// The root named `X:` (upper-case letter).
    Drive(char),
}

/// How the name scan finds candidates for a [`NameTerm`].
#[derive(Clone, Debug)]
pub(crate) enum Scan {
    /// Search the pool for an ASCII literal; then, if `non_ascii` is set,
    /// also test every name with a non-ASCII byte (needed when diacritics
    /// are ignored: `cafe` must find `café`).
    Ascii { lit: Box<Literal>, non_ascii: bool },
    /// Only names with a non-ASCII byte can match (the literal is non-ASCII
    /// after folding, and ASCII text never folds to it).
    NonAsciiOnly,
    /// Test every candidate (no literal, for example `???`).
    Every,
}

/// An ASCII literal and its searcher.
#[derive(Clone, Debug)]
pub(crate) struct Literal {
    /// Folded bytes (lower case when `ascii_fold`).
    pub bytes: Vec<u8>,
    /// Compare ASCII letters case-insensitively.
    pub ascii_fold: bool,
    pub finder: memmem::Finder<'static>,
}

/// A name matcher.
#[derive(Clone, Debug)]
pub(crate) struct NameTerm {
    pub pattern: Pattern,
    pub scan: Scan,
    /// A scan hit is a match: the pattern is the scanned literal alone.
    pub exact: bool,
    /// Match only the part after the name's last `\` (the path prefilter of
    /// [`PathTerm`]; normally the whole name).
    pub last_component: bool,
}

impl NameTerm {
    pub fn new(pattern: Pattern, last_component: bool) -> Self {
        let folding = pattern.folding();
        let scan = match pattern.scan_literal() {
            Some(l) if l.is_ascii() => Scan::Ascii {
                lit: Box::new(Literal {
                    ascii_fold: !folding.match_case && l.iter().any(u8::is_ascii_alphabetic),
                    finder: memmem::Finder::new(l).into_owned(),
                    bytes: l.to_vec(),
                }),
                non_ascii: !folding.match_diacritics,
            },
            Some(_) => Scan::NonAsciiOnly,
            None => Scan::Every,
        };
        let exact = !last_component
            && pattern.plain_literal().is_some()
            && matches!(scan, Scan::Ascii { .. });
        Self {
            pattern,
            scan,
            exact,
            last_component,
        }
    }

    /// Tests a name (WTF-8 bytes).
    pub fn matches(&self, name: &[u8]) -> bool {
        let name = if self.last_component {
            memchr::memrchr(b'\\', name).map_or(name, |i| &name[i + 1..])
        } else {
            name
        };
        with_folded(name, self.pattern.folding(), |h| self.pattern.is_match(h))
    }
}

/// Runs `f` on the folded form of `bytes`, using a per-thread buffer.
pub(crate) fn with_folded<R>(bytes: &[u8], folding: Folding, f: impl FnOnce(&[u8]) -> R) -> R {
    if folding.match_case && bytes.is_ascii() {
        return f(bytes);
    }
    thread_local! {
        static BUF: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    BUF.with(|b| {
        let mut buf = b.take();
        buf.clear();
        super::text::fold_bytes_into(bytes, folding, &mut buf);
        let r = f(&buf);
        b.replace(buf);
        r
    })
}

/// An `ext:` matcher: one whole-text pattern per extension.
#[derive(Clone, Debug)]
pub(crate) struct ExtMatcher {
    patterns: Vec<Pattern>,
    folding: Folding,
    /// Every extension is an ASCII literal: an ASCII extension is compared
    /// byte by byte (ignoring ASCII case unless Match Case), which is what
    /// folding gives for ASCII text. Other extensions take the folded path.
    ascii: Option<Vec<Vec<u8>>>,
}

impl ExtMatcher {
    fn new(t: &ExtTest) -> Self {
        let folding = Folding {
            match_case: t.match_case,
            match_diacritics: t.match_diacritics,
        };
        let patterns = t
            .extensions
            .iter()
            .map(|e| {
                let wildcards = t.wildcards && e.contains(['*', '?']);
                Pattern::new(e, folding, wildcards, true, true, false)
            })
            .collect();
        let literal = |e: &String| e.is_ascii() && !(t.wildcards && e.contains(['*', '?']));
        let ascii = t
            .extensions
            .iter()
            .all(literal)
            .then(|| t.extensions.iter().map(|e| e.as_bytes().to_vec()).collect());
        Self {
            patterns,
            folding,
            ascii,
        }
    }

    /// Tests an entry: folders have no extension.
    pub fn matches(&self, name: &[u8], folder: bool) -> bool {
        let ext = if folder { &[][..] } else { extension_of(name) };
        if let Some(lits) = &self.ascii
            && ext.is_ascii()
        {
            return lits.iter().any(|l| {
                if self.folding.match_case {
                    l == ext
                } else {
                    l.eq_ignore_ascii_case(ext)
                }
            });
        }
        with_folded(ext, self.folding, |h| {
            self.patterns.iter().any(|p| p.is_match(h))
        })
    }
}

/// A `stem:` matcher.
#[derive(Clone, Debug)]
pub(crate) enum StemTerm {
    Pattern(Pattern),
    Regex(regex::bytes::Regex),
}

impl StemTerm {
    fn new(spec: &TextSpec) -> Self {
        if spec.regex
            && let Some(re) = compile_regex(spec)
        {
            return Self::Regex(re);
        }
        let spec = if spec.regex {
            regex_fallback(spec)
        } else {
            spec.clone()
        };
        let folding = Folding {
            match_case: spec.match_case,
            match_diacritics: spec.match_diacritics,
        };
        Self::Pattern(Pattern::new(
            &spec.text,
            folding,
            spec.wildcards,
            spec.anchor_start,
            spec.anchor_end,
            spec.whole_words,
        ))
    }

    /// Tests an entry's stem (files: the name before the last `.`).
    pub fn matches(&self, name: &[u8], folder: bool) -> bool {
        let stem = if folder { name } else { stem_of(name) };
        match self {
            Self::Regex(re) => re.is_match(stem),
            Self::Pattern(p) => with_folded(stem, p.folding(), |h| p.is_match(h)),
        }
    }
}

/// A file name without its extension (all of it without a `.`).
pub(crate) fn stem_of(name: &[u8]) -> &[u8] {
    memchr::memrchr(b'.', name).map_or(name, |i| &name[..i])
}

/// A `regex:` term.
#[derive(Clone, Debug)]
pub(crate) struct RegexTerm {
    pub regex: regex::bytes::Regex,
    /// Match the full path instead of the name.
    pub path: bool,
}

/// A path term matched against the full path of each candidate.
#[derive(Clone, Debug)]
pub(crate) struct PathTerm {
    pub pattern: Pattern,
}

/// A plain path needle with 1 to [`MAX_SEQ_SEPARATORS`] `\` (see the module
/// docs). Folder state: bit `t` (t < k) = the path ends with `s0\..\st`
/// (`s0` as a suffix of a component); [`FULL`] = the path contains the needle.
#[derive(Clone, Debug)]
pub(crate) struct SeqTerm {
    pub folding: Folding,
    pub needle: Vec<u8>,
    /// Byte positions of the `\` in `needle`; `k = bs.len()`.
    pub bs: Vec<usize>,
}

/// State bit: the path contains the whole needle.
pub(crate) const FULL: u8 = 0x80;
/// Predicate bit: the name contains `\` (use the general step).
pub(crate) const COMPLEX: u8 = 0x80;

impl SeqTerm {
    pub fn k(&self) -> usize {
        self.bs.len()
    }

    /// Segment `s_t`.
    pub fn seg(&self, t: usize) -> &[u8] {
        let start = if t == 0 { 0 } else { self.bs[t - 1] + 1 };
        let end = if t == self.k() {
            self.needle.len()
        } else {
            self.bs[t]
        };
        &self.needle[start..end]
    }

    /// Predicates of a folded name without `\`: bit 0 ends with `s0`, bit t
    /// (1..k) equals `st`, bit k starts with `sk`; [`COMPLEX`] if the name
    /// contains `\`.
    pub fn preds(&self, w: &[u8]) -> u8 {
        if memchr::memchr(b'\\', w).is_some() {
            return COMPLEX;
        }
        let k = self.k();
        let mut p = u8::from(w.ends_with(self.seg(0)));
        for t in 1..k {
            if w == self.seg(t) {
                p |= 1 << t;
            }
        }
        if w.starts_with(self.seg(k)) {
            p |= 1 << k;
        }
        p
    }

    /// A folder's state from its parent's state and its name's predicates.
    pub fn step(&self, ps: u8, preds: u8) -> u8 {
        let k = self.k();
        let middle = ((1u8 << k) - 1) & !1;
        let mut s = (preds & 1) | ((ps << 1) & preds & middle);
        if ps & FULL != 0 || (ps >> (k - 1) & 1 != 0 && preds >> k & 1 != 0) {
            s |= FULL;
        }
        s
    }

    /// [`SeqTerm::step`] for a folded name that may contain `\`.
    pub fn step_general(&self, ps: u8, w: &[u8]) -> u8 {
        let k = self.k();
        let mut s = 0u8;
        for t in 0..k {
            let ends = w.ends_with(&self.needle[..self.bs[t]]);
            let joined =
                (0..t).any(|u| ps >> u & 1 != 0 && w == &self.needle[self.bs[u] + 1..self.bs[t]]);
            if ends || joined {
                s |= 1 << t;
            }
        }
        let crossing =
            (0..k).any(|u| ps >> u & 1 != 0 && w.starts_with(&self.needle[self.bs[u] + 1..]));
        if ps & FULL != 0 || crossing || memmem::find(w, &self.needle).is_some() {
            s |= FULL;
        }
        s
    }
}

/// Builds the plan for a resolved query.
pub(crate) fn build(node: &Node) -> Plan {
    let mut preps = Vec::new();
    let root = build_node(node, &mut preps);
    Plan { root, preps }
}

fn build_node(node: &Node, preps: &mut Vec<Prep>) -> PNode {
    match node {
        Node::All => PNode::All,
        Node::Nothing => PNode::Nothing,
        Node::Number { property, values } if property.needs_pass() => {
            let prep = match preps
                .iter()
                .position(|p| matches!(p, Prep::Derived(q) if q == property))
            {
                Some(i) => i,
                None => {
                    preps.push(Prep::Derived(*property));
                    preps.len() - 1
                }
            };
            PNode::Derived {
                prep,
                values: Arc::new(values.clone()),
            }
        }
        Node::Number { property, values } => PNode::Number {
            property: *property,
            values: Arc::new(values.clone()),
        },
        Node::DatePart {
            property,
            part,
            values,
            zone,
        } => PNode::DatePart {
            property: *property,
            part: *part,
            values: Arc::new(values.clone()),
            offsets: Arc::new(LocalOffsets::new(zone)),
        },
        Node::Stem(spec) if spec.regex => PNode::Stem(Arc::new(StemTerm::new(spec))),
        // A stem match is a name match without the end anchor (the stem is
        // a prefix of the name, followed by `.`): scan the names first.
        Node::Stem(spec) => PNode::And(vec![
            build_text(
                &TextSpec {
                    anchor_end: false,
                    path: false,
                    ..spec.clone()
                },
                preps,
            ),
            PNode::Stem(Arc::new(StemTerm::new(spec))),
        ]),
        Node::Relation { relation, inner } => {
            let inner = build_node(inner, preps);
            if matches!(inner, PNode::Nothing) {
                return PNode::Nothing;
            }
            preps.push(Prep::Relation {
                relation: *relation,
                inner: Box::new(inner),
            });
            PNode::Bits(preps.len() - 1)
        }
        Node::Attributes(t) => PNode::Attributes(Arc::new(t.clone())),
        Node::Extension(t) => PNode::Extension(Arc::new(ExtMatcher::new(t))),
        Node::Kind(KindFilter::Files) => PNode::Flags {
            mask: flags::FOLDER,
            value: 0,
        },
        Node::Kind(KindFilter::Folders) => PNode::Flags {
            mask: flags::FOLDER,
            value: flags::FOLDER,
        },
        Node::Drive(c) => {
            preps.push(Prep::PathFlag(Seed::Drive(*c)));
            PNode::PathFlag(preps.len() - 1)
        }
        Node::Text(spec) => build_text(spec, preps),
        Node::Not(x) => match build_node(x, preps) {
            PNode::Not(inner) => *inner,
            PNode::All => PNode::Nothing,
            PNode::Nothing => PNode::All,
            other => PNode::Not(Box::new(other)),
        },
        Node::And(xs) => {
            let mut items = Vec::new();
            for x in xs {
                match build_node(x, preps) {
                    PNode::All => {}
                    PNode::Nothing => return PNode::Nothing,
                    PNode::And(inner) => items.extend(inner),
                    other => items.push(other),
                }
            }
            items.sort_by_key(cost);
            match items.len() {
                0 => PNode::All,
                1 => items.pop().unwrap_or(PNode::All),
                _ => PNode::And(items),
            }
        }
        Node::Or(xs) => {
            let mut items = Vec::new();
            for x in xs {
                match build_node(x, preps) {
                    PNode::All => return PNode::All,
                    PNode::Nothing => {}
                    PNode::Or(inner) => items.extend(inner),
                    other => items.push(other),
                }
            }
            items.sort_by_key(cost);
            match items.len() {
                0 => PNode::Nothing,
                1 => items.pop().unwrap_or(PNode::All),
                _ => PNode::Or(items),
            }
        }
    }
}

/// Compiles a `regex:` term; `None` when the pattern is invalid (it is then a
/// literal text term, D-026).
pub(crate) fn compile_regex(spec: &TextSpec) -> Option<regex::bytes::Regex> {
    regex::bytes::RegexBuilder::new(&spec.text)
        .case_insensitive(!spec.match_case)
        .build()
        .ok()
}

/// The spec an invalid `regex:` term falls back to: its text as a plain
/// literal with the same settings.
pub(crate) fn regex_fallback(spec: &TextSpec) -> TextSpec {
    TextSpec {
        regex: false,
        wildcards: false,
        path: spec.path || spec.text.contains('\\'),
        ..spec.clone()
    }
}

fn build_text(spec: &TextSpec, preps: &mut Vec<Prep>) -> PNode {
    if spec.regex {
        return match compile_regex(spec) {
            Some(regex) => PNode::Regex(Arc::new(RegexTerm {
                regex,
                path: spec.path,
            })),
            None => build_text(&regex_fallback(spec), preps),
        };
    }
    let folding = Folding {
        match_case: spec.match_case,
        match_diacritics: spec.match_diacritics,
    };
    let pattern = Pattern::new(
        &spec.text,
        folding,
        spec.wildcards,
        spec.anchor_start,
        spec.anchor_end,
        spec.whole_words,
    );
    if !spec.path {
        return PNode::Name(Arc::new(NameTerm::new(pattern, false)));
    }
    if let Some(lit) = pattern.plain_literal() {
        let bs: Vec<usize> = memchr::memchr_iter(b'\\', lit).collect();
        if bs.is_empty() {
            preps.push(Prep::PathFlag(Seed::Name(Arc::new(NameTerm::new(
                pattern, false,
            )))));
            return PNode::PathFlag(preps.len() - 1);
        }
        if bs.len() <= MAX_SEQ_SEPARATORS {
            preps.push(Prep::PathSeq(Arc::new(SeqTerm {
                folding,
                needle: lit.to_vec(),
                bs,
            })));
            return PNode::PathSeq(preps.len() - 1);
        }
    }
    let generic = PNode::PathGeneric(Arc::new(PathTerm {
        pattern: pattern.clone(),
    }));
    match last_component_filter(&pattern, folding) {
        Some(filter) => PNode::And(vec![
            PNode::Name(Arc::new(NameTerm::new(filter, true))),
            generic,
        ]),
        None => generic,
    }
}

/// For a pattern anchored at the end, with a `\` and no `**` after its last
/// `\`: the part after the last `\` must match the last path component
/// exactly, so it filters names before full paths are built.
fn last_component_filter(p: &Pattern, folding: Folding) -> Option<Pattern> {
    let toks = p.tokens();
    let (ti, pos) = toks.iter().enumerate().rev().find_map(|(i, t)| match t {
        Token::Lit(l) => memchr::memrchr(b'\\', l).map(|pos| (i, pos)),
        _ => None,
    })?;
    if !p.anchor_end() || p.whole_words() {
        return None;
    }
    let mut suffix = String::new();
    let tail = match &toks[ti] {
        Token::Lit(l) => &l[pos + 1..],
        _ => return None,
    };
    suffix.push_str(std::str::from_utf8(tail).ok()?);
    for t in &toks[ti + 1..] {
        match t {
            Token::Lit(l) => suffix.push_str(std::str::from_utf8(l).ok()?),
            Token::One => suffix.push('?'),
            Token::Star => suffix.push('*'),
            Token::DoubleStar => return None,
        }
    }
    // Literal text was folded already; folding twice changes nothing, except
    // that a literal `*` or `?` from a non-wildcard pattern would turn into a
    // wildcard, which a filter may do (it only widens the filter).
    Some(Pattern::new(&suffix, folding, true, true, true, false))
}

/// Cost class of a node (smaller runs first).
pub(crate) fn cost(n: &PNode) -> u32 {
    match n {
        PNode::All | PNode::Nothing => 0,
        PNode::Flags { .. } => 1,
        PNode::Number { property, .. } => match property {
            NumberProperty::PathLength => 12,
            NumberProperty::Depth | NumberProperty::ParentFileId => 4,
            _ => 2,
        },
        PNode::Attributes(_) | PNode::Bits(_) | PNode::Derived { .. } => 2,
        PNode::DatePart { .. } => 22,
        PNode::Extension(_) => 15,
        PNode::Stem(_) => 25,
        PNode::Name(t) if t.exact => 10,
        PNode::Name(_) => 20,
        PNode::PathFlag(_) | PNode::PathSeq(_) => 30,
        PNode::PathGeneric(_) => 50,
        PNode::Regex(r) if !r.path => 60,
        PNode::Regex(_) => 70,
        PNode::Not(x) => cost(x),
        PNode::And(xs) | PNode::Or(xs) => xs.iter().map(cost).max().unwrap_or(0),
    }
}

/// True if every entry matching `new` also matches `old`, judged from the
/// query shape alone, so `new` can be evaluated over `old`'s results
/// (ARCHITECTURE 3.3, "Incremental refinement"). Conservative: false when
/// unsure.
///
/// Every top-level conjunct of `old` must be implied by a conjunct of `new`:
/// the same node, or a plain substring term with the same settings whose
/// folded text contains the old one (`repor` → `report`). Terms under `!`
/// or `|` only count when identical.
pub(crate) fn narrows(new: &Node, old: &Node) -> bool {
    let new_c = conjuncts(new);
    conjuncts(old)
        .iter()
        .all(|c| new_c.iter().any(|d| implies(d, c)))
}

fn conjuncts(n: &Node) -> Vec<&Node> {
    match n {
        Node::All => Vec::new(),
        Node::And(xs) => xs.iter().flat_map(conjuncts).collect(),
        other => vec![other],
    }
}

fn implies(d: &Node, c: &Node) -> bool {
    if d == c {
        return true;
    }
    match (d, c) {
        (Node::Nothing, _) => true,
        (
            Node::Number {
                property: p,
                values: a,
            },
            Node::Number {
                property: q,
                values: b,
            },
        ) => p == q && a.is_subset_of(b),
        (Node::Text(a), Node::Text(b)) => {
            if !a.is_plain_substring() || !b.is_plain_substring() {
                return false;
            }
            let same_settings = TextSpec {
                text: String::new(),
                ..a.clone()
            } == TextSpec {
                text: String::new(),
                ..b.clone()
            };
            let folding = Folding {
                match_case: a.match_case,
                match_diacritics: a.match_diacritics,
            };
            same_settings && fold_str(&a.text, folding).contains(&fold_str(&b.text, folding))
        }
        _ => false,
    }
}
