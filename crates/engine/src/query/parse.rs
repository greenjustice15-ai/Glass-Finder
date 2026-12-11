//! Search text to syntax tree ([`Ast`]), and the tree resolved against the
//! search options ([`Node`]).
//!
//! Grammar (PARITY 1.1), default precedence (OR binds tighter than AND):
//!
//! ```text
//! query   = and
//! and     = { or }                      separated by white space (or AND)
//! or      = unary { "|" unary }         white space around | is ignored
//! unary   = { "!" } primary             also NOT
//! primary = { prefix } ( function ":" value | "<" query [">"] | text )
//! prefix  = ["?"] name ["*"] ":"        a known modifier name
//! ```
//!
//! A function's value starts with any comparison characters (`<`, `>`, `=`,
//! `!`) and then reads like term text with `<` literal (`size:<1mb`).
//!
//! With [`Precedence::AndFirst`] the two binary levels swap. Nothing fails:
//!
//! - unknown `name:` prefixes and stray `>` are literal text;
//! - a missing `>` closes the group at the end; a dangling `|` or `!` is
//!   ignored; an unterminated quote runs to the end;
//! - nesting deeper than [`MAX_DEPTH`] makes `<` literal.
//!
//! The [`Ast`] keeps modifiers where they were written. [`resolve`] then
//! applies the options and the inherited modifiers, gives every term its
//! final settings and reads function values ([`super::value`]).

use super::lex::{
    self, Cursor, DateColumn, Function, Kinds, Macro, Modifier, ModifierKind, TextMode,
};
use super::options::{Precedence, SearchOptions};
use super::text::{self, Folding, Pattern, Syntax, Words};
use super::value::{
    self, AttrTest, Bounds, DateContext, DatePart, ExtTest, ValueSet, parse_attributes, parse_date,
    parse_number, parse_part, parse_size_with, wildcard_date,
};
use crate::index::store::{EntryId, Store};
use jiff::tz::TimeZone;
use std::cell::OnceCell;

/// Deepest `< >` nesting; deeper `<` characters are literal.
pub const MAX_DEPTH: usize = 128;

/// Parsed search text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ast {
    /// The expression.
    pub expr: Expr,
    /// `?modifier:` prefixes, in order: they apply to the whole query.
    pub globals: Vec<Modifier>,
}

/// A node of the syntax tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Expr {
    /// Nothing (empty search, or only operators): matches everything.
    Empty,
    /// One term.
    Term(Term),
    /// A function term (`size:>1mb`).
    Function(FunctionTerm),
    /// `modifiers:<expr>`, or a plain `<expr>` with no modifiers.
    Group {
        /// Modifiers written before the `<`.
        modifiers: Vec<Modifier>,
        /// The group's content.
        expr: Box<Expr>,
    },
    /// `!x`.
    Not(Box<Expr>),
    /// All of these.
    And(Vec<Expr>),
    /// Any of these.
    Or(Vec<Expr>),
}

/// A term: modifiers and text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Term {
    /// Modifiers written before the text, in order (later ones win).
    pub modifiers: Vec<Modifier>,
    /// The text, quotes removed.
    pub text: String,
    /// The text contained quotes.
    pub quoted: bool,
}

/// A function term: modifiers, the function and its value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FunctionTerm {
    /// Modifiers written before the function, in order.
    pub modifiers: Vec<Modifier>,
    /// The function.
    pub function: Function,
    /// The value as written, quotes removed.
    pub value: String,
    /// The value contained quotes.
    pub quoted: bool,
}

/// Parses search text. Never fails. With [`SearchOptions::regex`] the whole
/// text is one regular expression, as if `regex*:` stood before it (RX-002).
pub fn parse(text: &str, options: &SearchOptions) -> Ast {
    if options.regex && !text.is_empty() {
        return parse_with(&format!("regex*:{text}"), options, options.precedence);
    }
    let ast = parse_with(text, options, options.precedence);
    // `?and-precedence:` / `?or-precedence:` (SYN-009) anywhere in the text
    // set the precedence for the whole query: the last one wins.
    let wanted = ast.globals.iter().rev().find_map(|m| match (m.kind, m.on) {
        (ModifierKind::AndPrecedence, true) | (ModifierKind::OrPrecedence, false) => {
            Some(Precedence::AndFirst)
        }
        (ModifierKind::OrPrecedence, true) | (ModifierKind::AndPrecedence, false) => {
            Some(Precedence::OrFirst)
        }
        _ => None,
    });
    match wanted {
        Some(p) if p != options.precedence => parse_with(text, options, p),
        _ => ast,
    }
}

fn parse_with(text: &str, options: &SearchOptions, precedence: Precedence) -> Ast {
    let mut p = Parser {
        cur: Cursor::new(text),
        precedence,
        literal_ops: options.allow_literal_operators,
        globals: Vec::new(),
        global_regex: None,
        global_excl: None,
        scopes: Vec::new(),
    };
    let expr = p.parse_expr();
    // Only a group-closing `>` can stop `parse_expr` early at depth 0, and
    // depth 0 has no groups, so the text is consumed.
    debug_assert!(p.cur.at_end());
    Ast {
        expr,
        globals: p.globals,
    }
}

/// Lexing settings a group passes to its content.
#[derive(Clone, Copy, Debug)]
struct Scope {
    regex: Option<bool>,
    excl: Option<bool>,
}

struct Parser {
    cur: Cursor,
    precedence: Precedence,
    literal_ops: bool,
    globals: Vec<Modifier>,
    global_regex: Option<bool>,
    global_excl: Option<bool>,
    scopes: Vec<Scope>,
}

impl Parser {
    fn depth(&self) -> usize {
        self.scopes.len()
    }

    fn at_group_end(&self) -> bool {
        self.depth() > 0 && self.cur.peek() == Some('>')
    }

    /// Lexing setting for the next term: term modifiers, then the innermost
    /// group, then `?` globals seen so far.
    fn regex_mode(&self, term_mods: &[Modifier]) -> bool {
        last_setting(term_mods, ModifierKind::Regex)
            .or_else(|| self.scopes.last().and_then(|s| s.regex))
            .or(self.global_regex)
            .unwrap_or(false)
    }

    fn excl_enabled(&self) -> bool {
        self.scopes
            .last()
            .and_then(|s| s.excl)
            .or(self.global_excl)
            .unwrap_or(true)
    }

    fn at_or(&self) -> bool {
        self.cur.peek() == Some('|') || (self.literal_ops && self.cur.at_word("OR"))
    }

    fn eat_or(&mut self) -> bool {
        if self.cur.eat('|') {
            return true;
        }
        if self.literal_ops && self.cur.at_word("OR") {
            self.cur.set_pos(self.cur.pos() + 2);
            return true;
        }
        false
    }

    fn eat_and_word(&mut self) -> bool {
        if self.literal_ops && self.cur.at_word("AND") {
            self.cur.set_pos(self.cur.pos() + 3);
            return true;
        }
        false
    }

    /// End of the text, a group-closing `>`, `|`, or a literal `AND`/`OR`.
    fn at_operand_stop(&self) -> bool {
        self.cur.at_end()
            || self.at_group_end()
            || self.at_or()
            || (self.literal_ops && self.cur.at_word("AND"))
    }

    fn parse_expr(&mut self) -> Expr {
        match self.precedence {
            Precedence::OrFirst => self.parse_and_of_ors(),
            Precedence::AndFirst => self.parse_or_of_ands(),
        }
    }

    fn parse_and_of_ors(&mut self) -> Expr {
        let mut items = Vec::new();
        loop {
            self.cur.skip_space();
            if self.cur.at_end() || self.at_group_end() {
                break;
            }
            if self.eat_and_word() {
                continue; // a stray `AND` joins nothing
            }
            if self.eat_or() {
                // A leading `|` has an empty operand before it, which
                // matches everything (Everything: `|report` finds all).
                self.cur.skip_space();
                if let Some(e) = self.parse_or_chain() {
                    items.push(make_or(vec![Expr::Empty, e]));
                }
                continue;
            }
            if let Some(e) = self.parse_or_chain() {
                items.push(e);
            }
        }
        make_and(items)
    }

    fn parse_or_chain(&mut self) -> Option<Expr> {
        let first = self.parse_unary()?;
        let mut operands = vec![first];
        loop {
            let save = self.cur.pos();
            self.cur.skip_space();
            if !self.eat_or() {
                self.cur.set_pos(save);
                break;
            }
            self.cur.skip_space();
            if self.at_or() {
                continue; // `a||b`
            }
            match self.parse_unary() {
                Some(e) => operands.push(e),
                None => {
                    // A dangling `|`: its empty operand matches everything.
                    operands.push(Expr::Empty);
                    break;
                }
            }
        }
        Some(make_or(operands))
    }

    fn parse_or_of_ands(&mut self) -> Expr {
        let mut alternatives = Vec::new();
        let mut current = Vec::new();
        let mut saw_or = false;
        loop {
            self.cur.skip_space();
            if self.cur.at_end() || self.at_group_end() {
                break;
            }
            if self.eat_or() {
                // An empty alternative matches everything.
                alternatives.push(make_and(std::mem::take(&mut current)));
                saw_or = true;
                continue;
            }
            if self.eat_and_word() {
                continue;
            }
            if let Some(e) = self.parse_unary() {
                current.push(e);
            }
        }
        if saw_or || !current.is_empty() {
            alternatives.push(make_and(current));
        }
        make_or(alternatives)
    }

    /// `{ ! } primary`. `None` when nothing is consumed. A `!` with no operand
    /// right after it (white space, the end, `|`) negates the empty term, so
    /// it matches nothing: Everything finds nothing for `!`, `report !` and
    /// `! report`.
    fn parse_unary(&mut self) -> Option<Expr> {
        let mut nots = 0usize;
        let mut bare = false;
        loop {
            self.cur.skip_space();
            if self.excl_enabled() && self.cur.peek() == Some('!') {
                self.cur.bump();
                nots += 1;
                if self.cur.peek().is_none_or(lex::is_space) {
                    bare = true;
                    break;
                }
            } else if self.literal_ops && self.cur.at_word("NOT") {
                self.cur.set_pos(self.cur.pos() + 3);
                nots += 1;
            } else if let Some(p) = self.standalone_global() {
                // `?case:` on its own is not an operand: `a | ?case: b` is `a | b`.
                self.cur.set_pos(self.cur.pos() + p.len);
                self.register_global(p.modifier);
            } else {
                break;
            }
        }
        if bare || self.at_operand_stop() {
            return (nots > 0).then(|| {
                if nots % 2 == 1 {
                    Expr::Not(Box::new(Expr::Empty))
                } else {
                    Expr::Empty
                }
            });
        }
        let mut e = self.parse_primary();
        // `!!x` is `x`.
        if nots % 2 == 1 {
            e = Expr::Not(Box::new(e));
        }
        Some(e)
    }

    /// A `?modifier:` prefix followed by white space, the end, `|` or a
    /// group-closing `>`: a global with no term of its own.
    fn standalone_global(&self) -> Option<lex::Prefix> {
        let p = lex::scan_prefix(&self.cur).filter(|p| p.global && !p.star)?;
        let next = self.cur.peek_at(p.len);
        let stop =
            next.is_none_or(|c| lex::is_space(c) || c == '|' || (c == '>' && self.depth() > 0));
        stop.then_some(p)
    }

    fn register_global(&mut self, m: Modifier) {
        self.globals.push(m);
        match m.kind {
            ModifierKind::Regex => self.global_regex = Some(m.on),
            ModifierKind::ExclOperator => self.global_excl = Some(m.on),
            _ => {}
        }
    }

    /// Modifiers, then a group or term text. Consumes at least one character.
    fn parse_primary(&mut self) -> Expr {
        let mut mods = Vec::new();
        while let Some(p) = lex::scan_prefix(&self.cur) {
            self.cur.set_pos(self.cur.pos() + p.len);
            if p.global {
                self.register_global(p.modifier);
            } else {
                mods.push(p.modifier);
            }
            if p.star {
                // SYN-016: the rest of the query is this term's text.
                let text = self.cur.take_rest();
                return Expr::Term(Term {
                    modifiers: mods,
                    text,
                    quoted: false,
                });
            }
        }
        if let Some((function, len)) = lex::scan_function(&self.cur) {
            self.cur.set_pos(self.cur.pos() + len);
            let in_group = self.depth() > 0;
            let v = lex::scan_value(&mut self.cur, in_group);
            return Expr::Function(FunctionTerm {
                modifiers: mods,
                function,
                value: v.text,
                quoted: v.quoted,
            });
        }
        if self.cur.peek() == Some('<') && self.depth() < MAX_DEPTH {
            self.cur.bump();
            let outer = self.scopes.last().copied().unwrap_or(Scope {
                regex: None,
                excl: None,
            });
            self.scopes.push(Scope {
                regex: last_setting(&mods, ModifierKind::Regex).or(outer.regex),
                excl: last_setting(&mods, ModifierKind::ExclOperator).or(outer.excl),
            });
            let inner = self.parse_expr();
            self.scopes.pop();
            self.cur.eat('>');
            return Expr::Group {
                modifiers: mods,
                expr: Box::new(inner),
            };
        }
        let mode = TextMode {
            regex: self.regex_mode(&mods),
            in_group: self.depth() > 0,
            groups_allowed: self.depth() < MAX_DEPTH,
        };
        let t = lex::scan_text(&mut self.cur, mode);
        if mods.is_empty() && t.text.is_empty() && !t.quoted {
            return Expr::Empty;
        }
        Expr::Term(Term {
            modifiers: mods,
            text: t.text,
            quoted: t.quoted,
        })
    }
}

fn last_setting(mods: &[Modifier], kind: ModifierKind) -> Option<bool> {
    mods.iter().rev().find(|m| m.kind == kind).map(|m| m.on)
}

fn make_and(mut items: Vec<Expr>) -> Expr {
    match items.len() {
        0 => Expr::Empty,
        1 => items.pop().unwrap_or(Expr::Empty),
        _ => Expr::And(items),
    }
}

fn make_or(mut items: Vec<Expr>) -> Expr {
    match items.len() {
        0 => Expr::Empty,
        1 => items.pop().unwrap_or(Expr::Empty),
        _ => Expr::Or(items),
    }
}

// ----- resolution ------------------------------------------------------------

/// Files or folders.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum KindFilter {
    /// Files only (`file:`).
    Files,
    /// Folders only (`folder:`).
    Folders,
}

/// A number property that functions compare: a stored column, or a value
/// derived from the tree per query.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NumberProperty {
    /// Size (folder size for folders).
    Size,
    /// Date modified (FILETIME).
    DateModified,
    /// Date created (FILETIME).
    DateCreated,
    /// Date accessed (FILETIME).
    DateAccessed,
    /// Name length in UTF-16 units (derived).
    NameLength,
    /// Full path length in UTF-16 units (derived).
    PathLength,
    /// Number of ancestors: 0 for a root (derived).
    Depth,
    /// Children of a folder; unknown for files (derived).
    ChildCount(Kinds),
    /// Descendants of a folder; unknown for files (derived).
    DescendantCount(Kinds),
    /// NTFS file reference number: sequence << 48 | record (derived from
    /// the MFT columns).
    FileId,
    /// The parent's file reference number (derived).
    ParentFileId,
    /// Name length in UTF-8 bytes (derived).
    NameBytes,
    /// Full path length in UTF-8 bytes (derived).
    PathBytes,
    /// Other entries with the same parent; unknown for roots (derived).
    SiblingCount(Kinds),
}

impl NumberProperty {
    /// The store's column for a stored property, if indexed; `None` for a
    /// derived one.
    pub fn column(self, store: &Store) -> Option<&[u64]> {
        match self {
            Self::Size => store.size_column(),
            Self::DateModified => store.date_modified_column(),
            Self::DateCreated => store.date_created_column(),
            Self::DateAccessed => store.date_accessed_column(),
            _ => None,
        }
    }

    /// True for a value computed from the tree rather than stored.
    pub fn is_derived(self) -> bool {
        !matches!(
            self,
            Self::Size | Self::DateModified | Self::DateCreated | Self::DateAccessed
        )
    }

    /// True for a derived count, computed for the whole store before the
    /// entries are tested.
    pub fn needs_pass(self) -> bool {
        matches!(
            self,
            Self::ChildCount(_) | Self::DescendantCount(_) | Self::SiblingCount(_)
        )
    }

    /// A stored property's value; `None` when unknown, not indexed, or the
    /// property is derived.
    pub fn get(self, store: &Store, id: EntryId) -> Option<u64> {
        match self {
            Self::Size => store.size(id),
            Self::DateModified => store.date_modified(id),
            Self::DateCreated => store.date_created(id),
            Self::DateAccessed => store.date_accessed(id),
            _ => None,
        }
    }
}

/// How a tree function relates an entry to the entries its inner term
/// matches.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Relation {
    /// The parent matches.
    Parent,
    /// Some ancestor matches.
    Ancestor,
    /// Some child matches.
    Child,
    /// Some descendant matches.
    Descendant,
    /// Some other entry with the same parent matches.
    Sibling,
}

/// A resolved query: every term carries its final settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Node {
    /// Every entry.
    All,
    /// No entry (a function whose value cannot be read).
    Nothing,
    /// A number property within a value set (`size:`, `dm:` ...).
    Number {
        /// The property.
        property: NumberProperty,
        /// The values that match.
        values: ValueSet,
    },
    /// `attrib:`.
    Attributes(AttrTest),
    /// `ext:`, `extension:`.
    Extension(ExtTest),
    /// A part of a date (`dmyear:` ...) read in `zone`.
    DatePart {
        /// The date column.
        property: NumberProperty,
        /// Which part.
        part: DatePart,
        /// The accepted part values.
        values: ValueSet,
        /// The time zone dates are read in.
        zone: TimeZone,
    },
    /// A text term on the stem: the name without its extension (folders:
    /// the whole name).
    Stem(TextSpec),
    /// Entries related to the matches of `inner` (`parent:`, `child:` ...).
    Relation {
        /// The relation.
        relation: Relation,
        /// What the related entry must match.
        inner: Box<Node>,
    },
    /// `sibling:` with `$property:` references (`sibling:$stem:.jpg`,
    /// FN-040): entries with another entry of `kinds` in the same folder
    /// whose whole name matches `spec` with the references replaced by the
    /// entry's own values.
    SiblingTemplate {
        /// The kinds of sibling that count.
        kinds: Kinds,
        /// The value with its references.
        template: crate::props::Template,
        /// The settings; `text` is the template's text.
        spec: TextSpec,
    },
    /// Files or folders only.
    Kind(KindFilter),
    /// Entries on a drive: the term `d:` (PATH-005). Upper-case letter.
    Drive(char),
    /// A text or regex term.
    Text(TextSpec),
    /// Not.
    Not(Box<Node>),
    /// And.
    And(Vec<Node>),
    /// Or.
    Or(Vec<Node>),
}

/// A term with its settings resolved from the options and modifiers.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct TextSpec {
    /// The text (not folded).
    pub text: String,
    /// A regular expression (`regex:`), not text.
    pub regex: bool,
    /// Match case.
    pub match_case: bool,
    /// Match diacritics.
    pub match_diacritics: bool,
    /// Match whole words.
    pub whole_words: bool,
    /// Anchored at the start (`whole:`, `start-with:`, or a whole-name wildcard).
    pub anchor_start: bool,
    /// Anchored at the end (`whole:`, `end-with:`, or a whole-name wildcard).
    pub anchor_end: bool,
    /// `*`, `?` and `**` are wildcards in `text`.
    pub wildcards: bool,
    /// Match the full path instead of the name.
    pub path: bool,
    /// A match starts at a word edge (`prefix:`, OPT-005).
    pub prefix: bool,
    /// A match ends at a word edge (`suffix:`, OPT-006).
    pub suffix: bool,
    /// Punctuation is ignored (`ignore-punctuation:`, OPT-007).
    pub ignore_punctuation: bool,
    /// White space is ignored (`ignore-whitespace:`, OPT-008).
    pub ignore_whitespace: bool,
    /// The extended wildcard set (`#`, `[...]`, `\` escapes; an explicit
    /// `wildcards:`, WC-006).
    pub extended_wildcards: bool,
    /// `*` crosses `\` (`star-all:`, WC-008).
    pub star_all: bool,
    /// Regex: `.` matches a line break (`dot-all:`).
    pub dot_all: bool,
    /// Regex: `^` and `$` match at line breaks (`multi-line:`).
    pub multi_line: bool,
    /// Regex: quantifiers are lazy (`ungreedy:`).
    pub ungreedy: bool,
    /// The term is not highlighted in results (`no-highlight:`, MOD-030).
    pub no_highlight: bool,
}

impl TextSpec {
    /// A plain substring term: no regex, wildcards, anchors or word rules.
    pub fn is_plain_substring(&self) -> bool {
        !self.regex
            && !self.wildcards
            && !self.anchor_start
            && !self.anchor_end
            && !self.words().any()
    }

    /// The folding the term compares with.
    pub fn folding(&self) -> Folding {
        Folding {
            match_case: self.match_case,
            match_diacritics: self.match_diacritics,
            ignore_punctuation: self.ignore_punctuation,
            ignore_whitespace: self.ignore_whitespace,
            single: self.wildcards
                && super::text::has_wildcards(&self.text, self.extended_wildcards),
        }
    }

    /// The word-edge rules: whole words, `prefix:` and `suffix:`.
    pub fn words(&self) -> Words {
        Words {
            start: self.whole_words || self.prefix,
            end: self.whole_words || self.suffix,
        }
    }

    /// How the text is read.
    pub fn syntax(&self) -> Syntax {
        Syntax {
            wildcards: self.wildcards,
            extended: self.wildcards && self.extended_wildcards,
            star_all: self.star_all,
        }
    }

    /// The compiled pattern (for a text term, not a regex).
    pub fn pattern(&self) -> Pattern {
        Pattern::compile(
            &self.text,
            self.folding(),
            self.syntax(),
            self.anchor_start,
            self.anchor_end,
            self.words(),
        )
        .with_component_start(self.component_start())
    }

    /// A wildcard pattern on the path anchored at its start: it may start
    /// at any path component (Everything: `*\docs\*` finds the children
    /// of every `docs` folder, `path:*.txt` the `.txt` files).
    pub fn component_start(&self) -> bool {
        self.path && self.wildcards && self.anchor_start
    }
}

/// Modifier settings in effect (`None`: not given, the option decides).
#[derive(Clone, Copy, Debug, Default)]
struct Settings {
    case: Option<bool>,
    diacritics: Option<bool>,
    whole_words: Option<bool>,
    path: Option<bool>,
    whole: Option<bool>,
    start: Option<bool>,
    end: Option<bool>,
    regex: Option<bool>,
    wildcards: Option<bool>,
    metric: Option<bool>,
    prefix: Option<bool>,
    suffix: Option<bool>,
    punctuation: Option<bool>,
    whitespace: Option<bool>,
    star_all: Option<bool>,
    highlight: Option<bool>,
    dot_all: Option<bool>,
    multi_line: Option<bool>,
    ungreedy: Option<bool>,
}

impl Settings {
    fn apply(&mut self, m: &Modifier) {
        let slot = match m.kind {
            ModifierKind::Case => &mut self.case,
            ModifierKind::Diacritics => &mut self.diacritics,
            ModifierKind::WholeWords => &mut self.whole_words,
            ModifierKind::Path => &mut self.path,
            ModifierKind::Whole => &mut self.whole,
            ModifierKind::StartWith => &mut self.start,
            ModifierKind::EndWith => &mut self.end,
            ModifierKind::Regex => &mut self.regex,
            ModifierKind::Wildcards => &mut self.wildcards,
            ModifierKind::Metric => &mut self.metric,
            ModifierKind::Prefix => &mut self.prefix,
            ModifierKind::Suffix => &mut self.suffix,
            ModifierKind::IgnorePunctuation => &mut self.punctuation,
            ModifierKind::IgnoreWhitespace => &mut self.whitespace,
            ModifierKind::StarAll => &mut self.star_all,
            ModifierKind::Highlight => &mut self.highlight,
            ModifierKind::DotAll => &mut self.dot_all,
            ModifierKind::MultiLine => &mut self.multi_line,
            ModifierKind::Ungreedy => &mut self.ungreedy,
            // Filters are applied where they are written; `!` is lexing
            // only; precedence and reordering are read from the globals
            // (`parse`, `Query`).
            ModifierKind::File
            | ModifierKind::Folder
            | ModifierKind::ExclOperator
            | ModifierKind::AndPrecedence
            | ModifierKind::OrPrecedence
            | ModifierKind::Reorder
            | ModifierKind::Accepted => return,
        };
        *slot = Some(m.on);
    }

    /// The text has a wildcard: the extended set counts with an explicit
    /// `wildcards:` (WC-006).
    fn has_wildcards(&self, text: &str) -> bool {
        text::has_wildcards(text, self.wildcards == Some(true))
    }

    fn with(mut self, mods: &[Modifier]) -> Self {
        for m in mods {
            self.apply(m);
        }
        self
    }
}

/// Applies the options, `?` globals and inherited modifiers: the tree the
/// planner and the reference evaluator work from.
///
/// - Text modifiers on a group apply to every term inside it (SYN-020);
///   a term's own modifiers win over the group's, the group's over `?`
///   globals, and globals over the options.
/// - `file:` and `folder:` filter the term or group they are written on
///   (`file:<a|b>` = files AND (a OR b)); as globals they filter the whole
///   query.
/// - A term is matched against the full path when `path:` says so, else when
///   Match Path is on or the text contains `\` (for a regex: `\\`).
/// - A term `X:` (one letter and a colon) is a drive (PATH-005).
///
/// Date values are read against the system's date context, created only
/// when the query has one; [`resolve_at`] takes a given context.
pub fn resolve(ast: &Ast, options: &SearchOptions) -> Node {
    resolve_with(ast, options, &Dates::System(OnceCell::new(), *options))
}

/// [`resolve`] with date values read against `dates`.
pub fn resolve_at(ast: &Ast, options: &SearchOptions, dates: &DateContext) -> Node {
    resolve_with(ast, options, &Dates::Given(dates))
}

/// The date context, made on first use.
enum Dates<'a> {
    Given(&'a DateContext),
    /// The machine's clock and zone, with the week start and date order
    /// of the options.
    System(OnceCell<DateContext>, SearchOptions),
}

impl Dates<'_> {
    fn get(&self) -> &DateContext {
        match self {
            Self::Given(c) => c,
            Self::System(cell, o) => cell.get_or_init(|| {
                DateContext::system()
                    .with_first_day_of_week(o.first_day_of_week)
                    .with_date_order(o.date_order)
            }),
        }
    }
}

fn resolve_with(ast: &Ast, options: &SearchOptions, dates: &Dates<'_>) -> Node {
    let base = Settings::default().with(&ast.globals);
    let node = resolve_expr(&ast.expr, &base, options, dates);
    with_filters(node, &ast.globals)
}

fn with_filters(node: Node, mods: &[Modifier]) -> Node {
    let files = last_setting(mods, ModifierKind::File) == Some(true);
    let folders = last_setting(mods, ModifierKind::Folder) == Some(true);
    if !files && !folders {
        return node;
    }
    let mut items = Vec::new();
    if files {
        items.push(Node::Kind(KindFilter::Files));
    }
    if folders {
        items.push(Node::Kind(KindFilter::Folders));
    }
    if node != Node::All {
        items.push(node);
    }
    if items.len() == 1 {
        items.pop().unwrap_or(Node::All)
    } else {
        Node::And(items)
    }
}

fn resolve_expr(e: &Expr, inherited: &Settings, o: &SearchOptions, dates: &Dates<'_>) -> Node {
    let each = |xs: &[Expr]| {
        xs.iter()
            .map(|x| resolve_expr(x, inherited, o, dates))
            .collect()
    };
    match e {
        Expr::Empty => Node::All,
        Expr::Not(x) => Node::Not(Box::new(resolve_expr(x, inherited, o, dates))),
        Expr::And(xs) => Node::And(each(xs)),
        Expr::Or(xs) => Node::Or(each(xs)),
        Expr::Group { modifiers, expr } => {
            let inner = resolve_expr(expr, &inherited.with(modifiers), o, dates);
            with_filters(inner, modifiers)
        }
        Expr::Term(t) => {
            let s = inherited.with(&t.modifiers);
            with_filters(resolve_term(&t.text, &s, o), &t.modifiers)
        }
        Expr::Function(f) => {
            let s = inherited.with(&f.modifiers);
            with_filters(resolve_function(f, &s, o, dates), &f.modifiers)
        }
    }
}

/// A function term. Text settings (`case:`, `diacritics:`, wildcards)
/// apply to `ext:`; number values ignore them.
fn resolve_function(f: &FunctionTerm, s: &Settings, o: &SearchOptions, dates: &Dates<'_>) -> Node {
    let number = |property, values: Option<ValueSet>| {
        values.map_or(Node::Nothing, |values| Node::Number { property, values })
    };
    let date = |property| {
        if f.value.contains('*') {
            return wildcard_dates(&f.value, property, dates.get());
        }
        number(
            property,
            value::parse_numbers(&f.value, |v| parse_date(v, dates.get()), Bounds::Period),
        )
    };
    let case = s.case.unwrap_or(o.match_case);
    let diacritics = s.diacritics.unwrap_or(o.match_diacritics);
    let wildcards = s.wildcards.unwrap_or(o.wildcards);
    match f.function {
        Function::Size => number(
            NumberProperty::Size,
            value::parse_numbers(
                &f.value,
                |v| parse_size_with(v, s.metric.unwrap_or(false)),
                Bounds::Exact,
            ),
        ),
        Function::DateModified => date(NumberProperty::DateModified),
        Function::DateCreated => date(NumberProperty::DateCreated),
        Function::DateAccessed => date(NumberProperty::DateAccessed),
        Function::Attributes => parse_attributes(&f.value).map_or(Node::Nothing, Node::Attributes),
        Function::Ext => Node::Extension(ExtTest::list(&f.value, wildcards, case, diacritics)),
        Function::Extension => {
            Node::Extension(ExtTest::single(&f.value, wildcards, case, diacritics))
        }
        Function::Macro(m) => {
            let filter = Node::Extension(ExtTest::list(macro_extensions(m), false, false, false));
            match resolve_term(&f.value, s, o) {
                Node::All => filter,
                term => Node::And(vec![filter, term]),
            }
        }
        Function::Name => text_node(&f.value, s, o, Some(false)),
        Function::FullPath => text_node(&f.value, s, o, Some(true)),
        Function::Stem => {
            if f.value.is_empty() {
                // Every entry with a stem: `.profile` has none (Everything).
                Node::Not(Box::new(Node::Stem(TextSpec {
                    anchor_start: true,
                    anchor_end: true,
                    ..text_spec("", s, o, Some(false))
                })))
            } else {
                Node::Stem(text_spec(&f.value, s, o, Some(false)))
            }
        }
        Function::Location => relation(Relation::Parent, text_node(&f.value, s, o, Some(true))),
        Function::ParentPath => relation(
            Relation::Parent,
            relation(Relation::Parent, text_node(&f.value, s, o, Some(true))),
        ),
        Function::Parent => relation(Relation::Parent, exact(&path_value(&f.value), s, o, true)),
        Function::Ancestor => {
            relation(Relation::Ancestor, exact(&path_value(&f.value), s, o, true))
        }
        // The name functions match a part of the name, as in Everything
        // (M3.2c): `child:x.txt` finds a folder with `box.txt` in it.
        Function::ParentName => relation(Relation::Parent, text_node(&f.value, s, o, Some(false))),
        Function::AncestorName => {
            relation(Relation::Ancestor, text_node(&f.value, s, o, Some(false)))
        }
        Function::Child(k) => relation(
            Relation::Child,
            of_kind(k, text_node(&f.value, s, o, Some(false))),
        ),
        Function::Descendant(k) => relation(
            Relation::Descendant,
            of_kind(k, text_node(&f.value, s, o, Some(false))),
        ),
        Function::Sibling(k) => match sibling_template(k, &f.value, s, o) {
            Some(node) => node,
            None => relation(Relation::Sibling, of_kind(k, exact(&f.value, s, o, false))),
        },
        Function::DatePart(column, part) => {
            let property = match column {
                DateColumn::Modified => NumberProperty::DateModified,
                DateColumn::Created => NumberProperty::DateCreated,
                DateColumn::Accessed => NumberProperty::DateAccessed,
            };
            let ctx = dates.get();
            parse_part(&f.value, part, ctx).map_or(Node::Nothing, |values| Node::DatePart {
                property,
                part,
                values,
                zone: ctx.zone().clone(),
            })
        }
        Function::Root => counted(NumberProperty::Depth, "0"),
        Function::Empty => counted(NumberProperty::ChildCount(Kinds::All), "0"),
        Function::NameLength => counted(NumberProperty::NameLength, &f.value),
        Function::PathLength => counted(NumberProperty::PathLength, &f.value),
        Function::Depth => counted(NumberProperty::Depth, &f.value),
        Function::ChildCount(k) => counted(NumberProperty::ChildCount(k), &f.value),
        Function::DescendantCount(k) => counted(NumberProperty::DescendantCount(k), &f.value),
        Function::FileId => counted(NumberProperty::FileId, &f.value),
        Function::ParentFileId => counted(NumberProperty::ParentFileId, &f.value),
        Function::NameBytes => counted(NumberProperty::NameBytes, &f.value),
        Function::PathBytes => counted(NumberProperty::PathBytes, &f.value),
        Function::SiblingCount(k) => counted(NumberProperty::SiblingCount(k), &f.value),
        Function::Property(id) => {
            use crate::props::PropertyKind as K;
            let metric = s.metric.unwrap_or(false);
            let values = match crate::props::info(id).kind {
                K::Number | K::Fixed(_) => {
                    value::parse_numbers(&f.value, parse_number, Bounds::Exact)
                }
                K::Size => {
                    value::parse_numbers(&f.value, |v| parse_size_with(v, metric), Bounds::Exact)
                }
                K::Date if !f.value.contains('*') => {
                    value::parse_numbers(&f.value, |v| parse_date(v, dates.get()), Bounds::Period)
                }
                K::Duration => value::parse_duration(&f.value),
                K::Date | K::Text | K::Bytes | K::Dimensions | K::None => None,
            };
            not_gathered(values)
        }
    }
}

/// A property Glass Finder does not gather (D-046): its value is unknown for
/// every entry, so the term matches everything when its values include
/// `unknown` and nothing otherwise (also when the value cannot be read).
fn not_gathered(values: Option<ValueSet>) -> Node {
    match values {
        Some(v) if v.contains(value::UNKNOWN) => Node::All,
        _ => Node::Nothing,
    }
}

/// `sibling:` whose value refers to properties of the entry (`$stem:`);
/// `None` without references, and for regex (whose `$` is an anchor).
fn sibling_template(k: Kinds, value: &str, s: &Settings, o: &SearchOptions) -> Option<Node> {
    if s.regex.unwrap_or(false) {
        return None;
    }
    let template = crate::props::Template::parse(value)?;
    // The settings come from the literal parts: property values are
    // literal text (the expansion marks their wildcard characters). Like
    // `exact`, the whole name must match.
    let spec = text_spec(&template.literal_text(), s, o, Some(false));
    Some(Node::SiblingTemplate {
        kinds: k,
        template,
        spec: TextSpec {
            whole_words: false,
            prefix: false,
            suffix: false,
            anchor_start: true,
            anchor_end: true,
            ..spec
        },
    })
}

/// A date value with `*` fields (`dm:2024-*-25`, DATE-008): the parts it
/// fixes, ANDed; a `;` list ORs its items. A comparison or a value that
/// is not such a date matches nothing.
fn wildcard_dates(text: &str, property: NumberProperty, ctx: &DateContext) -> Node {
    let mut items = Vec::new();
    for item in text.split(';') {
        let item = item.trim();
        let node = if item.contains('*') {
            match wildcard_date(item) {
                Some(parts) if parts.is_empty() => Node::Number {
                    property,
                    values: ValueSet::from_ranges(vec![(0, value::MAX_KNOWN)], false),
                },
                Some(parts) => Node::And(
                    parts
                        .into_iter()
                        .map(|(part, span)| Node::DatePart {
                            property,
                            part,
                            values: ValueSet::from_ranges(vec![(span.lo, span.hi)], false),
                            zone: ctx.zone().clone(),
                        })
                        .collect(),
                ),
                // Not a date with `*` fields: read as a value (one that
                // cannot be read is 0, so `dm:>*-1` is every date).
                None => match value::parse_numbers(item, |v| parse_date(v, ctx), Bounds::Period) {
                    Some(values) => Node::Number { property, values },
                    None => return Node::Nothing,
                },
            }
        } else {
            match value::parse_numbers(item, |v| parse_date(v, ctx), Bounds::Period) {
                Some(values) => Node::Number { property, values },
                None => return Node::Nothing,
            }
        };
        items.push(node);
    }
    if items.len() == 1 {
        items.pop().unwrap_or(Node::Nothing)
    } else {
        Node::Or(items)
    }
}

/// A derived number compared with a plain number value.
fn counted(property: NumberProperty, value: &str) -> Node {
    value::parse_numbers(value, parse_number, Bounds::Exact)
        .map_or(Node::Nothing, |values| Node::Number { property, values })
}

fn relation(relation: Relation, inner: Node) -> Node {
    match inner {
        Node::Nothing => Node::Nothing,
        inner => Node::Relation {
            relation,
            inner: Box::new(inner),
        },
    }
}

/// Restricts a tree function's inner term to files or folders.
fn of_kind(k: Kinds, inner: Node) -> Node {
    let filter = match k {
        Kinds::All => return inner,
        Kinds::Files => Node::Kind(KindFilter::Files),
        Kinds::Folders => Node::Kind(KindFilter::Folders),
    };
    match inner {
        Node::All => filter,
        inner => Node::And(vec![filter, inner]),
    }
}

/// The extensions of a built-in macro: the default filters of 1.5.0.1424b,
/// verbatim (FLT-003).
pub fn macro_extensions(m: Macro) -> &'static str {
    match m {
        Macro::Audio => {
            "aac;ac3;adt;adts;aif;aifc;aiff;amr;ape;au;cda;dts;ec3;fla;flac;lpcm;m1a;m2a;m3u;m3u8;m4a;m4b;m4p;mid;midi;mka;mp2;mp3;mpa;mpc;oga;ogg;opus;ra;rmi;snd;wav;wax;weba;wma"
        }
        Macro::Compressed => {
            "7z;ace;arj;bz2;cab;gz;gzip;jar;r00;r01;r02;r03;r04;r05;r06;r07;r08;r09;r10;r11;r12;r13;r14;r15;r16;r17;r18;r19;r20;r21;r22;r23;r24;r25;r26;r27;r28;r29;rar;tar;tgz;z;zip"
        }
        Macro::Document => {
            "asm;c;cc;chm;cpp;cs;css;csv;cxx;doc;docm;docx;dot;dotm;dotx;efu;epub;h;hpp;htm;html;hxx;ini;java;js;json;lua;md;mht;mhtml;mobi;odp;ods;odt;ofd;pdf;php;pl;potm;potx;ppam;pps;ppsm;ppsx;ppt;pptm;pptx;ps1xml;pssc;pub;py;rtf;sldm;sldx;sql;tsv;txt;vb;vsd;wpd;wps;wri;xlam;xls;xlsb;xlsm;xlsx;xltm;xltx;xml;xsl"
        }
        Macro::Executable => "bat;cmd;exe;msi;msp;msu;ps1;scr;vbs",
        Macro::Image => {
            "ani;apng;avif;avifs;bmp;bpg;cur;dds;gif;heic;heics;heif;heifs;hif;ico;jfi;jfif;jif;jpe;jpeg;jpg;jxl;jxr;pcx;png;psb;psd;svg;tga;tif;tiff;wdp;webp;wmf"
        }
        Macro::Video => {
            "3g2;3gp;3gp2;3gpp;amv;asf;asx;avi;bdmv;bik;d2v;divx;drc;dsa;dsm;dss;dsv;evo;f4v;flc;fli;flic;flv;hdmov;ifo;ivf;m1v;m2p;m2t;m2ts;m2v;m4v;mkv;mod;mov;mp2v;mp4;mp4v;mpe;mpeg;mpg;mpls;mpv2;mpv4;mts;ogm;ogv;ogx;pss;pva;qt;ram;ratdvd;rm;rmm;rmvb;roq;rpm;smil;smk;swf;tod;tp;tpr;ts;tts;uvu;vob;vp6;webm;wm;wmp;wmv;wmx;wvx"
        }
    }
}

/// A path value without its trailing `\` (`C:\` is the root `C:`).
fn path_value(v: &str) -> String {
    v.strip_suffix('\\').unwrap_or(v).to_owned()
}

/// A whole-name (or whole-path) term: what `parent:`, `child:` and the
/// other tree functions compare with (D-043). Empty: any entry.
fn exact(text: &str, s: &Settings, o: &SearchOptions, path: bool) -> Node {
    if text.is_empty() {
        return Node::All;
    }
    let spec = text_spec(text, s, o, Some(path));
    Node::Text(TextSpec {
        whole_words: false,
        prefix: false,
        suffix: false,
        anchor_start: true,
        anchor_end: true,
        ..spec
    })
}

/// A text term with a forced target (`name:`, `full-path:`); empty: any
/// entry.
fn text_node(text: &str, s: &Settings, o: &SearchOptions, path: Option<bool>) -> Node {
    if text.is_empty() {
        Node::All
    } else {
        Node::Text(text_spec(text, s, o, path))
    }
}

fn resolve_term(text: &str, s: &Settings, o: &SearchOptions) -> Node {
    if text.is_empty() {
        return Node::All;
    }
    let regex = s.regex.unwrap_or(false);
    // A lone `\` finds the folders, roots included (Everything, M3.2c).
    if text == "\\" && !regex && s.wildcards != Some(true) {
        return Node::Kind(KindFilter::Folders);
    }
    let wildcards = !regex && s.wildcards.unwrap_or(o.wildcards) && s.has_wildcards(text);
    if !regex && !wildcards {
        let b = text.as_bytes();
        if b.len() == 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
            return Node::Drive(char::from(b[0].to_ascii_uppercase()));
        }
    }
    Node::Text(text_spec(text, s, o, None))
}

/// A term's settings; `path` forces the target (else `path:`, Match Path or
/// a `\` in the text decide).
fn text_spec(text: &str, s: &Settings, o: &SearchOptions, path: Option<bool>) -> TextSpec {
    let regex = s.regex.unwrap_or(false);
    // An explicit `wildcards:` makes the term a whole-name pattern even
    // without a wildcard (Everything: `wildcards:report` finds only names
    // that are `report`), and `\` escapes the next character there.
    let explicit = !regex && s.wildcards == Some(true);
    let wildcards =
        explicit || (!regex && s.wildcards.unwrap_or(o.wildcards) && s.has_wildcards(text));
    let has_backslash = if regex || explicit {
        text.contains("\\\\")
    } else {
        text.contains('\\')
    };
    let whole = s.whole.unwrap_or(false);
    let wildcard_whole = wildcards && o.match_whole_filename_with_wildcards;
    TextSpec {
        text: text.to_owned(),
        regex,
        match_case: s.case.unwrap_or(o.match_case),
        match_diacritics: s.diacritics.unwrap_or(o.match_diacritics),
        whole_words: s.whole_words.unwrap_or(o.match_whole_word),
        anchor_start: whole || s.start.unwrap_or(false) || wildcard_whole,
        anchor_end: whole || s.end.unwrap_or(false) || wildcard_whole,
        wildcards,
        path: path.unwrap_or_else(|| s.path.unwrap_or(o.match_path || has_backslash)),
        prefix: s.prefix.unwrap_or(o.match_prefix),
        suffix: s.suffix.unwrap_or(o.match_suffix),
        ignore_punctuation: s.punctuation.unwrap_or(o.ignore_punctuation),
        ignore_whitespace: s.whitespace.unwrap_or(o.ignore_whitespace),
        extended_wildcards: s.wildcards == Some(true),
        star_all: s.star_all.unwrap_or(false),
        dot_all: s.dot_all.unwrap_or(false),
        multi_line: s.multi_line.unwrap_or(false),
        ungreedy: s.ungreedy.unwrap_or(false),
        no_highlight: s.highlight == Some(false),
    }
}

#[cfg(test)]
mod tests;
