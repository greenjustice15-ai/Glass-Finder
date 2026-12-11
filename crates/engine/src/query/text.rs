//! Text matching: case and diacritic folding, and compiled patterns
//! (substring, whole word, anchored, wildcards).
//!
//! # Folding
//!
//! Matching compares folded text with a folded pattern. Folding works one
//! character at a time ([`fold_char`]):
//!
//! - **Diacritics** (when not matched; measured against Everything in
//!   M3.2c): the character's compatibility decomposition without its
//!   combining marks, up to four characters (`é` → `e`, `Å` → `A`, `ｒ` → `r`,
//!   the ideographic space → space, `ﬁ` → `fi`); combining marks are dropped;
//!   the letters Everything expands without a decomposition: `æ` → `ae`,
//!   `œ` → `oe`, `ø` → `o`, `ł` → `l`, `đ` and `ð` → `d`, `ß` → `ss`, `ẞ` →
//!   `SS`, `ı` → `i`, `þ` → `th`, `ħ` → `h`, and the hyphens U+2010, U+2011
//!   and the en dash → `-`. Hangul syllables stay (their decomposition is
//!   jamo, not marks). This happens with Match Case too (`{case} ß` finds
//!   `ss`), so it can turn a non-ASCII character into ASCII.
//! - **Single characters** ([`Folding::single`]): wildcard patterns fold
//!   each character to exactly one: an expansion keeps the character, and
//!   combining marks stay (Everything's `*a?e*` finds `Straße`, `a*.txt`
//!   does not find `æble.txt`).
//! - **Case** (when not matched): the simple lower-case mapping, when it is a
//!   single character; final sigma folds like sigma. The case fold alone
//!   never turns a non-ASCII character into an ASCII one (the Kelvin sign
//!   `K` stays itself), so with Match Diacritics an ASCII pattern can only
//!   match ASCII characters and the name scan may look for it in raw bytes;
//!   with diacritics folded, the scan also folds the non-ASCII names.
//!   Diacritic folding comes first, so with both folds on `K` (Kelvin) →
//!   `K` → `k`.
//!
//! Names are WTF-8; an unpaired surrogate reads as U+FFFD. Folded text is
//! UTF-8, so patterns compare bytes.
//!
//! These decisions are recorded in PARITY section 15 (D-023, D-024).

use std::sync::OnceLock;
use unicode_normalization::char::{decompose_compatible, is_combining_mark};

/// What a fold ignores.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Folding {
    /// Case is significant.
    pub match_case: bool,
    /// Diacritics are significant.
    pub match_diacritics: bool,
    /// Punctuation folds away (`ignore-punctuation:`, OPT-007, D-045).
    pub ignore_punctuation: bool,
    /// White space folds away (`ignore-whitespace:`, OPT-008).
    pub ignore_whitespace: bool,
    /// Every character folds to exactly one: no expansions (`ß` stays one
    /// character) and combining marks stay. Wildcard patterns match this
    /// way (D-024).
    pub single: bool,
}

impl Folding {
    /// No folding at all.
    pub const EXACT: Self = Self::new(true, true);

    /// Case and diacritics as given; punctuation and white space count.
    pub const fn new(match_case: bool, match_diacritics: bool) -> Self {
        Self {
            match_case,
            match_diacritics,
            ignore_punctuation: false,
            ignore_whitespace: false,
            single: false,
        }
    }

    /// Some characters fold away entirely, so folded text can be shorter
    /// than the raw text even when it is ASCII.
    pub fn drops_characters(&self) -> bool {
        self.ignore_punctuation || self.ignore_whitespace
    }
}

/// Punctuation for `ignore-punctuation:` (D-045): ASCII punctuation but `\`
/// (the path separator), the General Punctuation block, CJK punctuation
/// and the full-width ASCII punctuation forms.
pub fn is_punctuation(c: char) -> bool {
    if c.is_ascii() {
        return c.is_ascii_punctuation() && c != '\\';
    }
    matches!(
        c as u32,
        0x2010..=0x2027
            | 0x2030..=0x205E
            | 0x3001..=0x3003
            | 0x3008..=0x3011
            | 0x3014..=0x301F
            | 0xFF01..=0xFF0F
            | 0xFF1A..=0xFF20
            | 0xFF3B..=0xFF40
            | 0xFF5B..=0xFF65
    )
}

/// The folded form of one character: up to four characters (an expansion
/// like `ß` → `ss`), or none (a character folded away).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Folded {
    buf: [char; 4],
    len: u8,
    pos: u8,
}

impl Folded {
    const NONE: Self = Self {
        buf: ['\0'; 4],
        len: 0,
        pos: 0,
    };

    fn one(c: char) -> Self {
        Self {
            buf: [c, '\0', '\0', '\0'],
            len: 1,
            pos: 0,
        }
    }

    fn of(chars: &[char]) -> Self {
        let mut f = Self::NONE;
        for &c in chars.iter().take(4) {
            f.buf[usize::from(f.len)] = c;
            f.len += 1;
        }
        f
    }

    /// The single character, when the fold is exactly one.
    pub fn single(self) -> Option<char> {
        (self.len == 1).then_some(self.buf[0])
    }

    /// The folded characters.
    pub fn as_slice(&self) -> &[char] {
        &self.buf[usize::from(self.pos)..usize::from(self.len)]
    }
}

impl Iterator for Folded {
    type Item = char;

    fn next(&mut self) -> Option<char> {
        (self.pos < self.len).then(|| {
            self.pos += 1;
            self.buf[usize::from(self.pos - 1)]
        })
    }
}

/// Folds one character (see the module docs); empty when it folds away (a
/// combining mark with diacritics ignored, punctuation or white space when
/// ignored).
pub fn fold_char(c: char, f: Folding) -> Folded {
    if f.ignore_whitespace && c.is_whitespace() {
        return Folded::NONE;
    }
    if f.ignore_punctuation && is_punctuation(c) {
        return Folded::NONE;
    }
    if c.is_ascii() {
        return Folded::one(if f.match_case {
            c
        } else {
            c.to_ascii_lowercase()
        });
    }
    let mut out = if f.match_diacritics {
        Folded::one(c)
    } else {
        match strip_diacritics(c) {
            s if f.single && s.len != 1 => Folded::one(c),
            s => s,
        }
    };
    if !f.match_case {
        for i in 0..usize::from(out.len) {
            out.buf[i] = fold_case(out.buf[i]);
        }
    }
    out
}

/// The case fold of one character: the simple lower-case mapping when it is
/// one character and not ASCII for a non-ASCII character; final sigma folds
/// like sigma.
fn fold_case(c: char) -> char {
    if c.is_ascii() {
        return c.to_ascii_lowercase();
    }
    if c == 'ς' {
        return 'σ';
    }
    let mut lower = c.to_lowercase();
    match (lower.next(), lower.next()) {
        (Some(l), None) if !l.is_ascii() => l,
        _ => c,
    }
}

/// Removes diacritics from one non-ASCII character (see the module docs).
fn strip_diacritics(c: char) -> Folded {
    let cp = c as u32;
    if cp < 0x1_0000 {
        let v = bmp_table()[cp as usize];
        return match v {
            DROP => Folded::NONE,
            v if v & EXPANSION != 0 => Folded::of(expansions()[(v & !EXPANSION) as usize]),
            v => char::from_u32(v).map_or(Folded::NONE, Folded::one),
        };
    }
    compute_strip(c)
}

const DROP: u32 = u32::MAX;
/// Marks a table entry that is an index into [`expansions`].
const EXPANSION: u32 = 0x8000_0000;

fn bmp_table() -> &'static [u32] {
    static TABLE: OnceLock<Box<[u32]>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut list: Vec<&'static [char]> = Vec::new();
        let table = (0..0x1_0000u32)
            .map(|cp| match char::from_u32(cp) {
                None => cp, // surrogate code points never reach the table
                Some(c) if c.is_ascii() => cp,
                Some(c) => {
                    let f = compute_strip(c);
                    match f.as_slice() {
                        [] => DROP,
                        [one] => u32::from(*one),
                        more => {
                            let i = list.iter().position(|e| *e == more).unwrap_or_else(|| {
                                list.push(Box::leak(more.to_vec().into_boxed_slice()));
                                list.len() - 1
                            });
                            EXPANSION | i as u32
                        }
                    }
                }
            })
            .collect();
        let _ = EXPANSIONS.set(list);
        table
    })
}

static EXPANSIONS: OnceLock<Vec<&'static [char]>> = OnceLock::new();

fn expansions() -> &'static [&'static [char]] {
    bmp_table();
    EXPANSIONS.get().map_or(&[], Vec::as_slice)
}

/// Letters without a decomposition that Everything folds (D-024).
fn special(c: char) -> Option<&'static str> {
    Some(match c {
        'æ' => "ae",
        'Æ' => "AE",
        'œ' => "oe",
        'Œ' => "OE",
        'ø' => "o",
        'Ø' => "O",
        'ł' => "l",
        'Ł' => "L",
        'ŀ' => "l",
        'Ŀ' => "L",
        'đ' | 'ð' => "d",
        'Đ' | 'Ð' => "D",
        'ß' => "ss",
        'ẞ' => "SS",
        'ı' => "i",
        'þ' => "th",
        'Þ' => "TH",
        'ħ' => "h",
        'Ħ' => "H",
        '\u{2010}' | '\u{2011}' | '\u{2013}' => "-",
        _ => return None,
    })
}

fn compute_strip(c: char) -> Folded {
    if is_combining_mark(c) {
        return Folded::NONE;
    }
    if ('\u{AC00}'..='\u{D7A3}').contains(&c) {
        return Folded::one(c);
    }
    if let Some(s) = special(c) {
        let v: Vec<char> = s.chars().collect();
        return Folded::of(&v);
    }
    let mut out: Vec<char> = Vec::new();
    decompose_compatible(c, |d| {
        if !is_combining_mark(d) {
            out.push(d);
        }
    });
    match out.len() {
        1..=4 => Folded::of(&out),
        _ => Folded::one(c),
    }
}

/// Folds a string.
pub fn fold_str(s: &str, f: Folding) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        for c in fold_char(c, f) {
            out.push(c);
        }
    }
    out
}

/// Folds WTF-8 bytes (a name or a path) into `out` as UTF-8; unpaired
/// surrogates and other malformed sequences become U+FFFD.
pub fn fold_bytes_into(bytes: &[u8], f: Folding, out: &mut Vec<u8>) {
    if bytes.is_ascii() {
        if f.drops_characters() {
            // `fold_char` for ASCII, byte by byte.
            out.extend(bytes.iter().filter_map(|&b| {
                let gone = (f.ignore_whitespace && char::from(b).is_whitespace())
                    || (f.ignore_punctuation && b.is_ascii_punctuation() && b != b'\\');
                (!gone).then(|| {
                    if f.match_case {
                        b
                    } else {
                        b.to_ascii_lowercase()
                    }
                })
            }));
        } else if f.match_case {
            out.extend_from_slice(bytes);
        } else {
            out.extend(bytes.iter().map(u8::to_ascii_lowercase));
        }
        return;
    }
    let mut buf = [0u8; 4];
    let mut rest = bytes;
    while !rest.is_empty() {
        let (valid, bad) = match std::str::from_utf8(rest) {
            Ok(s) => (s, 0),
            Err(e) => {
                let v = e.valid_up_to();
                let tail = &rest[v..];
                // A WTF-8 surrogate (ED A0..BF xx) is one character, like
                // `Name::to_string_lossy` shows it.
                let len = if tail.len() >= 3
                    && tail[0] == 0xED
                    && (0xA0..=0xBF).contains(&tail[1])
                    && tail[2] & 0xC0 == 0x80
                {
                    3
                } else {
                    e.error_len().unwrap_or(tail.len())
                };
                // `valid_up_to` bytes are UTF-8.
                (std::str::from_utf8(&rest[..v]).unwrap_or_default(), len)
            }
        };
        for c in valid.chars() {
            for c in fold_char(c, f) {
                out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
            }
        }
        if bad == 0 {
            break;
        }
        out.extend_from_slice("\u{FFFD}".as_bytes());
        rest = &rest[valid.len() + bad..];
    }
}

/// Folds WTF-8 bytes into a `String` (see [`fold_bytes_into`]).
pub fn fold_bytes(bytes: &[u8], f: Folding) -> String {
    let mut out = Vec::with_capacity(bytes.len());
    fold_bytes_into(bytes, f, &mut out);
    // `fold_bytes_into` writes UTF-8 only.
    String::from_utf8(out).unwrap_or_default()
}

/// A word character for whole-word matching: a letter or digit (D-025).
pub fn is_word_char(c: char) -> bool {
    c.is_alphanumeric()
}

// ----- patterns --------------------------------------------------------------

/// The marker before a character that an entity (`&ast:`, SYN-014) made
/// literal: the character after it is never a wildcard. NUL never occurs in
/// typed text or in names.
pub const LITERAL_MARK: char = '\0';

/// The text without [`LITERAL_MARK`]s, for uses that know no wildcards.
pub fn strip_literal_marks(s: &str) -> std::borrow::Cow<'_, str> {
    if s.contains(LITERAL_MARK) {
        std::borrow::Cow::Owned(s.replace(LITERAL_MARK, ""))
    } else {
        std::borrow::Cow::Borrowed(s)
    }
}

/// True if `text` has a wildcard character outside [`LITERAL_MARK`]s.
pub fn has_wildcards(text: &str, extended: bool) -> bool {
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            LITERAL_MARK => {
                chars.next();
            }
            '*' | '?' => return true,
            '#' | '[' if extended => return true,
            _ => {}
        }
    }
    false
}

/// How pattern text is read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Syntax {
    /// `*`, `?` and `**` are wildcards.
    pub wildcards: bool,
    /// The 1.5 extended set (`wildcards:`, WC-006): also `#` (an ASCII
    /// digit), `[abc]`, `[a-z]` and `[!abc]` (one character, never `\`),
    /// and `\` escapes the next character (`\\\\` is a path separator;
    /// checked with the oracle in M3.2c).
    pub extended: bool,
    /// `*` also crosses `\` (`star-all:`, WC-008).
    pub star_all: bool,
}

/// Where a match must meet word edges: both for whole words (OPT-002),
/// the start for `prefix:` (OPT-005), the end for `suffix:` (OPT-006).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Words {
    /// The match starts at a word edge.
    pub start: bool,
    /// The match ends at a word edge.
    pub end: bool,
}

impl Words {
    /// Whole words: both edges, or neither.
    pub const fn whole(on: bool) -> Self {
        Self { start: on, end: on }
    }

    /// Any edge rule.
    pub fn any(self) -> bool {
        self.start || self.end
    }
}

/// One element of a compiled pattern.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Token {
    /// Folded literal text (UTF-8).
    Lit(Vec<u8>),
    /// `?`: one character, not `\`.
    One,
    /// `*`: any characters except `\`.
    Star,
    /// `**`: any characters.
    DoubleStar,
    /// `#`: one ASCII digit (extended set).
    Digit,
    /// `[...]`: one character (not `\`) in, or with `negated` not in, the
    /// folded ranges (extended set).
    Class {
        /// Inclusive character ranges.
        ranges: Vec<(char, char)>,
        /// `[!...]`.
        negated: bool,
    },
}

/// A compiled text pattern: folded literals and wildcards, with anchors and
/// the word-edge rules. A plain substring term is one literal and no anchors.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pattern {
    tokens: Vec<Token>,
    anchor_start: bool,
    /// `anchor_start` allows any path component start (after a `\`).
    component_start: bool,
    anchor_end: bool,
    words: Words,
    folding: Folding,
}

impl Pattern {
    /// Compiles `text`. With `wildcards`, `*`, `**` and `?` are wildcards;
    /// otherwise every character is literal.
    pub fn new(
        text: &str,
        folding: Folding,
        wildcards: bool,
        anchor_start: bool,
        anchor_end: bool,
        whole_words: bool,
    ) -> Self {
        let syntax = Syntax {
            wildcards,
            ..Syntax::default()
        };
        Self::compile(
            text,
            folding,
            syntax,
            anchor_start,
            anchor_end,
            Words::whole(whole_words),
        )
    }

    /// Compiles `text` with the full set of options.
    pub fn compile(
        text: &str,
        folding: Folding,
        syntax: Syntax,
        anchor_start: bool,
        anchor_end: bool,
        words: Words,
    ) -> Self {
        let folding = Folding {
            single: folding.single || (syntax.wildcards && has_wildcards(text, syntax.extended)),
            ..folding
        };
        let mut tokens = Vec::new();
        let mut lit = String::new();
        let mut chars = text.chars().peekable();
        let flush = |lit: &mut String, tokens: &mut Vec<Token>| {
            if !lit.is_empty() {
                tokens.push(Token::Lit(std::mem::take(lit).into_bytes()));
            }
        };
        let push_lit = |lit: &mut String, c: char| {
            for f in fold_char(c, folding) {
                lit.push(f);
            }
        };
        let wild = syntax.wildcards;
        let ext = wild && syntax.extended;
        while let Some(c) = chars.next() {
            match c {
                LITERAL_MARK => {
                    if let Some(n) = chars.next() {
                        push_lit(&mut lit, n);
                    }
                }
                '*' if wild => {
                    flush(&mut lit, &mut tokens);
                    let mut double = syntax.star_all;
                    while chars.peek() == Some(&'*') {
                        chars.next();
                        double = true;
                    }
                    let t = if double {
                        Token::DoubleStar
                    } else {
                        Token::Star
                    };
                    match tokens.last_mut() {
                        Some(last @ (Token::Star | Token::DoubleStar)) => {
                            if t == Token::DoubleStar {
                                *last = Token::DoubleStar;
                            }
                        }
                        _ => tokens.push(t),
                    }
                }
                '?' if wild => {
                    flush(&mut lit, &mut tokens);
                    tokens.push(Token::One);
                }
                '#' if ext => {
                    flush(&mut lit, &mut tokens);
                    tokens.push(Token::Digit);
                }
                '\\' if ext => {
                    if let Some(n) = chars.next() {
                        push_lit(&mut lit, n);
                    }
                }
                '[' if ext => match class(&mut chars.clone(), folding) {
                    Some((token, used)) => {
                        flush(&mut lit, &mut tokens);
                        tokens.push(token);
                        for _ in 0..used {
                            chars.next();
                        }
                    }
                    None => push_lit(&mut lit, c),
                },
                _ => push_lit(&mut lit, c),
            }
        }
        flush(&mut lit, &mut tokens);
        Self {
            tokens,
            anchor_start,
            component_start: false,
            anchor_end,
            words,
            folding,
        }
    }

    /// With `on`, the start anchor also allows a match right after any `\`
    /// (a wildcard pattern on the path).
    #[must_use]
    pub fn with_component_start(mut self, on: bool) -> Self {
        self.component_start = on && self.anchor_start;
        self
    }

    /// The tokens.
    pub fn tokens(&self) -> &[Token] {
        &self.tokens
    }

    /// Anchored at the end.
    pub fn anchor_end(&self) -> bool {
        self.anchor_end
    }

    /// The word-edge rules.
    pub fn words(&self) -> Words {
        self.words
    }

    /// The folding the pattern was compiled with.
    pub fn folding(&self) -> Folding {
        self.folding
    }

    /// The literal, if the pattern is a plain substring (one literal, no
    /// anchors, no word rule).
    pub fn plain_literal(&self) -> Option<&[u8]> {
        match self.tokens.as_slice() {
            [Token::Lit(l)] if !self.anchor_start && !self.anchor_end && !self.words.any() => {
                Some(l)
            }
            _ => None,
        }
    }

    /// The literal a scan should look for: every match contains it. The
    /// longest ASCII literal if there is one, else the longest literal.
    pub fn scan_literal(&self) -> Option<&[u8]> {
        let lits = self.tokens.iter().filter_map(|t| match t {
            Token::Lit(l) => Some(l.as_slice()),
            _ => None,
        });
        let ascii = lits
            .clone()
            .filter(|l| l.is_ascii())
            .max_by_key(|l| l.len());
        ascii.or_else(|| lits.max_by_key(|l| l.len()))
    }

    /// True if the folded text matches.
    pub fn is_match(&self, hay: &[u8]) -> bool {
        let (a0, a1, w) = (self.anchor_start, self.anchor_end, self.words);
        let no_sep = || memchr::memchr(b'\\', hay).is_none();
        if self.component_start {
            return self.dp_match(hay);
        }
        match self.tokens.as_slice() {
            [Token::Lit(l)] => return lit_match(hay, l, a0, a1, w),
            [Token::Star, Token::Lit(l)] if a0 && a1 && !w.any() && no_sep() => {
                return hay.ends_with(l);
            }
            [Token::Lit(l), Token::Star] if a0 && a1 && !w.any() && no_sep() => {
                return hay.starts_with(l);
            }
            [Token::Star, Token::Lit(l), Token::Star] if a0 && a1 && !w.any() && no_sep() => {
                return memchr::memmem::find(hay, l).is_some();
            }
            _ => {}
        }
        self.dp_match(hay)
    }

    /// General matcher: dynamic programming over (token, byte position),
    /// right to left, two rows. O(tokens × bytes).
    fn dp_match(&self, hay: &[u8]) -> bool {
        let n = hay.len();
        let mut next = vec![false; n + 1];
        let mut row = vec![false; n + 1];
        for (j, slot) in next.iter_mut().enumerate() {
            *slot = (!self.anchor_end || j == n) && (!self.words.end || boundary_after(hay, j));
        }
        let step = |j: usize| (j + char_len(hay[j])).min(n);
        for tok in self.tokens.iter().rev() {
            for j in (0..=n).rev() {
                row[j] = match tok {
                    Token::Lit(l) => hay[j..].starts_with(l) && next[j + l.len()],
                    Token::One => j < n && hay[j] != b'\\' && next[step(j)],
                    Token::Star => next[j] || (j < n && hay[j] != b'\\' && row[step(j)]),
                    Token::DoubleStar => next[j] || (j < n && row[step(j)]),
                    Token::Digit => j < n && hay[j].is_ascii_digit() && next[j + 1],
                    Token::Class { ranges, negated } => {
                        j < n
                            && hay[j] != b'\\'
                            && char_at(hay, j).is_some_and(|c| {
                                ranges.iter().any(|&(a, b)| (a..=b).contains(&c)) != *negated
                            })
                            && next[step(j)]
                    }
                };
            }
            std::mem::swap(&mut row, &mut next);
        }
        // `next` now holds the first token's row.
        (0..=n).any(|s| {
            is_char_start(hay, s)
                && (!self.anchor_start || s == 0 || (self.component_start && hay[s - 1] == b'\\'))
                && (!self.words.start || boundary_before(hay, s))
                && next[s]
        })
    }
}

/// Reads a character class after `[` (`abc]`, `!a-z]`): the token and how
/// many characters it used, or `None` without a closing `]` or with an
/// empty set. Members are folded like the text.
fn class(
    chars: &mut std::iter::Peekable<std::str::Chars<'_>>,
    folding: Folding,
) -> Option<(Token, usize)> {
    let mut used = 0;
    let mut take = |chars: &mut std::iter::Peekable<std::str::Chars<'_>>| {
        used += 1;
        chars.next()
    };
    let negated = chars.peek() == Some(&'!');
    if negated {
        take(chars);
    }
    let mut members: Vec<char> = Vec::new();
    let mut ranges = Vec::new();
    loop {
        let c = take(chars)?;
        match c {
            ']' if !members.is_empty() || !ranges.is_empty() => break,
            '\\' => members.push(take(chars)?),
            '-' if !members.is_empty() && chars.peek().is_some_and(|&n| n != ']') => {
                let lo = members.pop()?;
                let hi = match take(chars)? {
                    '\\' => take(chars)?,
                    h => h,
                };
                let (lo, hi) = if hi < lo { (hi, lo) } else { (lo, hi) };
                ranges.push((lo, hi));
            }
            c => members.push(c),
        }
    }
    let fold = |c: char| fold_char(c, folding).single();
    let mut out: Vec<(char, char)> = Vec::new();
    for c in members {
        if let Some(f) = fold(c) {
            out.push((f, f));
        }
    }
    for (lo, hi) in ranges {
        // A range folds its ends (`A-Z` → `a-z`).
        if let (Some(a), Some(b)) = (fold(lo), fold(hi)) {
            out.push(if a <= b { (a, b) } else { (b, a) });
        }
    }
    (!out.is_empty()).then_some((
        Token::Class {
            ranges: out,
            negated,
        },
        used,
    ))
}

/// A single literal with anchors and the word-edge rules.
fn lit_match(hay: &[u8], l: &[u8], a0: bool, a1: bool, w: Words) -> bool {
    let n = hay.len();
    match (a0, a1) {
        (true, true) => hay == l,
        (true, false) => hay.starts_with(l) && (!w.end || boundary_after(hay, l.len())),
        (false, true) => hay.ends_with(l) && (!w.start || boundary_before(hay, n - l.len())),
        (false, false) => {
            if !w.any() {
                return memchr::memmem::find(hay, l).is_some();
            }
            if l.is_empty() {
                return (0..=n).any(|i| {
                    is_char_start(hay, i)
                        && (!w.start || boundary_before(hay, i))
                        && (!w.end || boundary_after(hay, i))
                });
            }
            memchr::memmem::find_iter(hay, l).any(|p| {
                (!w.start || boundary_before(hay, p))
                    && (!w.end || boundary_after(hay, p + l.len()))
            })
        }
    }
}

/// Length of the UTF-8 sequence starting with `b` (1 for continuation bytes).
fn char_len(b: u8) -> usize {
    match b {
        0xF0..=0xFF => 4,
        0xE0..=0xEF => 3,
        0xC0..=0xDF => 2,
        _ => 1,
    }
}

fn is_char_start(hay: &[u8], i: usize) -> bool {
    i >= hay.len() || (hay[i] & 0xC0) != 0x80
}

/// The character ending at byte `i`, if any.
fn char_before(hay: &[u8], i: usize) -> Option<char> {
    if i == 0 {
        return None;
    }
    let mut s = i - 1;
    while s > 0 && (hay[s] & 0xC0) == 0x80 && i - s < 4 {
        s -= 1;
    }
    std::str::from_utf8(&hay[s..i]).ok()?.chars().next()
}

/// The character starting at byte `i`, if any.
fn char_at(hay: &[u8], i: usize) -> Option<char> {
    if i >= hay.len() {
        return None;
    }
    let end = (i + char_len(hay[i])).min(hay.len());
    std::str::from_utf8(&hay[i..end]).ok()?.chars().next()
}

/// A match may start or end at `i` under the whole-word rule: no word runs
/// across `i` (a word character on both sides). A match edge that is itself
/// a separator (`\me`, ` data`) therefore needs nothing from its neighbour.
pub(crate) fn word_edge_ok(hay: &[u8], i: usize) -> bool {
    !(char_before(hay, i).is_some_and(is_word_char) && char_at(hay, i).is_some_and(is_word_char))
}

fn boundary_before(hay: &[u8], i: usize) -> bool {
    word_edge_ok(hay, i)
}

fn boundary_after(hay: &[u8], i: usize) -> bool {
    word_edge_ok(hay, i)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CI: Folding = Folding::new(false, false);
    const CASE: Folding = Folding::new(true, false);
    const DIAC: Folding = Folding::new(false, true);

    fn pat(text: &str, f: Folding, wild: bool, a0: bool, a1: bool, ww: bool) -> Pattern {
        Pattern::new(text, f, wild, a0, a1, ww)
    }

    fn m(p: &Pattern, hay: &str) -> bool {
        p.is_match(fold_bytes(hay.as_bytes(), p.folding()).as_bytes())
    }

    #[test]
    fn folding() {
        assert_eq!(fold_str("Café", CI), "cafe");
        assert_eq!(fold_str("Café", CASE), "Cafe");
        assert_eq!(fold_str("Café", DIAC), "café");
        assert_eq!(fold_str("cafe\u{301}", CI), "cafe");
        assert_eq!(fold_str("cafe\u{301}", DIAC), "cafe\u{301}");
        // Everything's expansions (D-024), also with Match Case.
        assert_eq!(fold_str("Ærø Straße", CI), "aero strasse");
        assert_eq!(fold_str("Ærø Straße", CASE), "AEro Strasse");
        assert_eq!(fold_str("Ærø Straße", DIAC), "ærø straße");
        assert_eq!(fold_str("ıł–ｒ\u{3000}ﬁ", CASE), "il-r fi");
        assert_eq!(fold_str("ΣΊΣΥΦΟΣ σίσυφος", CI), "σισυφοσ σισυφοσ");
        // Wildcard patterns fold one character to one (no expansion, marks
        // stay).
        let single = Folding { single: true, ..CI };
        assert_eq!(
            fold_str("Ærø Straße cafe\u{301}", single),
            "æro straße cafe\u{301}"
        );
        assert_eq!(fold_str("ÅNGSTRÖM", CI), "angstrom");
        // The Kelvin sign folds to `k` only through its decomposition.
        assert_eq!(fold_str("\u{212A}", DIAC), "\u{212A}");
        assert_eq!(fold_str("\u{212A}", CI), "k");
        assert_eq!(fold_str("İstanbul", DIAC), "İstanbul");
        assert_eq!(fold_str("İstanbul", CI), "istanbul");
        assert_eq!(fold_str("한국어", CI), "한국어");
        assert_eq!(fold_str("ΑΡΧΕΊΟ", CI), "αρχειο");
        assert_eq!(fold_bytes(b"a\xED\xA0\x80b", CI), "a\u{FFFD}b");
        assert_eq!(fold_str("Ǖ", CI), "u");
    }

    #[test]
    fn substrings_and_anchors() {
        let p = pat("rep", CI, false, false, false, false);
        assert_eq!(p.plain_literal(), Some(&b"rep"[..]));
        assert!(m(&p, "Report.pdf"));
        assert!(!m(&p, "rap"));
        let p = pat("rep", CI, false, true, false, false);
        assert!(m(&p, "report") && !m(&p, "a report"));
        let p = pat("pdf", CI, false, false, true, false);
        assert!(m(&p, "a.PDF") && !m(&p, "pdf.txt"));
        let p = pat("report.pdf", CI, false, true, true, false);
        assert!(m(&p, "Report.PDF") && !m(&p, "report.pdf.bak"));
        let p = pat("cafe", CI, false, false, false, false);
        assert!(m(&p, "Le Café") && m(&p, "cafe\u{301}"));
        let p = pat("cafe", DIAC, false, false, false, false);
        assert!(!m(&p, "Le Café"));
    }

    #[test]
    fn whole_words() {
        // OPT-002 / MOD-011
        let p = pat("data", CI, false, false, false, true);
        assert!(m(&p, "data.txt"));
        assert!(m(&p, "my data"));
        assert!(m(&p, "my_data"));
        assert!(!m(&p, "database"));
        assert!(!m(&p, "metadata"));
        assert!(m(&p, "metadata data"));
        let p = pat("é", DIAC, false, false, false, true);
        assert!(m(&p, "a é b") && !m(&p, "aé"));
    }

    #[test]
    fn wildcards() {
        // WC-001 .. WC-004
        let p = pat("*.mp3", CI, true, true, true, false);
        assert!(m(&p, "Song.MP3"));
        assert!(!m(&p, "song.mp3.bak"));
        let p = pat("foo*", CI, true, true, true, false);
        assert!(m(&p, "foobar") && !m(&p, "afoo"));
        let p = pat("*foo*", CI, true, true, true, false);
        assert!(m(&p, "afoob"));
        let p = pat("a?c", CI, true, true, true, false);
        assert!(m(&p, "abc") && m(&p, "aéc") && !m(&p, "ac") && !m(&p, "abbc"));
        // `*` does not cross `\`, `**` does.
        let p = pat("c:\\*.exe", CI, true, true, true, false);
        assert!(m(&p, "C:\\a.exe") && !m(&p, "C:\\w\\a.exe"));
        let p = pat("c:\\**.exe", CI, true, true, true, false);
        assert!(m(&p, "C:\\w\\a.exe"));
        let p = pat("a?b", CI, true, true, true, false);
        assert!(!m(&p, "a\\b"));
        // WC-005: anywhere when not anchored.
        let p = pat("b*d", CI, true, false, false, false);
        assert!(m(&p, "abcde"));
        let p = pat("*", CI, true, true, true, false);
        assert!(m(&p, "anything") && m(&p, ""));
        let p = pat("**x", CI, true, true, true, false);
        assert!(m(&p, "a\\bx"));
        let p = pat("rep*", CI, true, false, false, true);
        assert!(m(&p, "the report") && !m(&p, "prep"));
        assert_eq!(
            pat("a**b*c", CI, true, true, true, false).scan_literal(),
            Some(&b"c"[..])
        );
        assert_eq!(
            pat("*é*xy*", DIAC, true, true, true, false).scan_literal(),
            Some(&b"xy"[..])
        );
        assert_eq!(
            pat("*é*", DIAC, true, true, true, false).scan_literal(),
            Some("é".as_bytes())
        );
        assert_eq!(pat("?*?", CI, true, true, true, false).scan_literal(), None);
    }

    const PUNCT: Folding = Folding {
        ignore_punctuation: true,
        ..CI
    };
    const SPACE: Folding = Folding {
        ignore_whitespace: true,
        ..CI
    };

    fn cp(text: &str, f: Folding, syntax: Syntax, anchored: bool, words: Words) -> Pattern {
        Pattern::compile(text, f, syntax, anchored, anchored, words)
    }

    const EXT: Syntax = Syntax {
        wildcards: true,
        extended: true,
        star_all: false,
    };

    #[test]
    fn punctuation_and_white_space_fold_away() {
        // OPT-007, OPT-008 (D-045)
        assert_eq!(fold_str("Re-Port v1.2 (final)!", PUNCT), "report v12 final");
        assert_eq!(fold_str("a b\tc\u{3000}d", SPACE), "abcd");
        // `\` is the path separator, never punctuation.
        assert_eq!(fold_str("c:\\a-b", PUNCT), "c\\ab");
        assert_eq!(fold_str("「x」、y", PUNCT), "xy");
        assert_eq!(fold_bytes(b"a.b", PUNCT), "ab");
        assert!(PUNCT.drops_characters() && !CI.drops_characters());
        let p = pat("re-port", PUNCT, false, false, false, false);
        assert!(m(&p, "Report.txt") && m(&p, "re.port") && !m(&p, "re port"));
    }

    #[test]
    fn word_start_and_end() {
        // OPT-005, OPT-006
        let start = Words {
            start: true,
            end: false,
        };
        let end = Words {
            start: false,
            end: true,
        };
        let p = cp("rep", CI, Syntax::default(), false, start);
        assert!(m(&p, "the report") && m(&p, "x-rep") && !m(&p, "prep"));
        let p = cp("port", CI, Syntax::default(), false, end);
        assert!(m(&p, "report.txt") && !m(&p, "portal") && m(&p, "export portal port"));
        let p = cp("", CI, Syntax::default(), false, start);
        assert!(m(&p, "abc"));
        let wild = Syntax {
            wildcards: true,
            ..Syntax::default()
        };
        let p = cp("r*t", CI, wild, false, end);
        assert!(m(&p, "report") && m(&p, "rat.") && !m(&p, "rats"));
        assert_eq!(
            Words::whole(true),
            Words {
                start: true,
                end: true
            }
        );
        assert!(!Words::default().any());
    }

    #[test]
    fn extended_wildcard_set() {
        // WC-006
        let p = cp("file#.txt", CI, EXT, true, Words::default());
        assert!(m(&p, "file7.txt") && !m(&p, "fileX.txt") && !m(&p, "file٣.txt"));
        let p = cp("[a-c]x", CI, EXT, true, Words::default());
        assert!(m(&p, "Bx") && !m(&p, "dx"));
        let p = cp("[!a-c]x", CI, EXT, true, Words::default());
        assert!(m(&p, "dx") && !m(&p, "bx") && !m(&p, "\\x"));
        let p = cp("[c-a]", CI, EXT, true, Words::default());
        assert!(m(&p, "b"));
        let p = cp("[]]", CI, EXT, true, Words::default());
        assert!(m(&p, "]"));
        let p = cp("[a-]", CI, EXT, true, Words::default());
        assert!(m(&p, "-") && m(&p, "a") && !m(&p, "b"));
        let p = cp("[\\]x]", CI, EXT, true, Words::default());
        assert!(m(&p, "]") && m(&p, "x") && !m(&p, "\\"));
        let p = cp("[é]", CI, EXT, true, Words::default());
        assert!(m(&p, "E") && m(&p, "é"));
        // Unclosed: literal.
        let p = cp("[ab", CI, EXT, true, Words::default());
        assert!(m(&p, "[ab") && !m(&p, "a"));
        assert_eq!(p.tokens(), [Token::Lit(b"[ab".to_vec())]);
        // Without the extended set `#` and `[` are literal.
        let wild = Syntax {
            wildcards: true,
            ..Syntax::default()
        };
        let p = cp("[a]#", CI, wild, true, Words::default());
        assert!(m(&p, "[a]#") && !m(&p, "a1"));
        assert!(has_wildcards("a#", true) && !has_wildcards("a#", false));
        assert!(has_wildcards("[x]", true) && !has_wildcards("\0*", true));
    }

    #[test]
    fn star_all_and_literal_marks() {
        // WC-008
        let all = Syntax {
            wildcards: true,
            star_all: true,
            ..Syntax::default()
        };
        let p = cp("c:\\*.exe", CI, all, true, Words::default());
        assert!(m(&p, "C:\\w\\a.exe"));
        // SYN-014: an entity-made `*` is literal.
        let p = pat("a\0*b", CI, true, true, true, false);
        assert!(m(&p, "a*b") && !m(&p, "axb"));
        let p = pat("a\0?", CI, false, false, false, false);
        assert_eq!(p.plain_literal(), Some(&b"a?"[..]));
        assert_eq!(strip_literal_marks("a\0*b"), "a*b");
    }

    #[test]
    fn ascii_fold_matches_the_char_fold() {
        let all = Folding {
            ignore_punctuation: true,
            ignore_whitespace: true,
            ..CI
        };
        for f in [
            PUNCT,
            SPACE,
            all,
            Folding {
                match_case: true,
                ..all
            },
        ] {
            let ascii: String = (0u8..128).map(char::from).collect();
            assert_eq!(
                fold_bytes(ascii.as_bytes(), f),
                fold_str(&ascii, f),
                "{f:?}"
            );
        }
    }
}
