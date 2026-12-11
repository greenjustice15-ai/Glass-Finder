//! Everything's name collation (D-018, measured with the oracle in M3.2c).
//!
//! The reference copy sorted the 20 089 names of the oracle tree in an
//! order that this comparison reproduces with no inversion. It is close to
//! Windows Explorer's "logical" order:
//!
//! - The hyphen, the apostrophe, the hyphen and dash characters U+2010,
//!   U+2011, U+2013 and U+2014, and combining marks are ignored.
//! - Digit runs compare by their value (`file9` < `file10`); leading zeros
//!   do not count.
//! - Symbols sort before digits, digits before letters, letters before
//!   emoji and other pictographs. ASCII symbols are in Windows' order
//!   (space `!"#$%&()*,./:;?@[\]^_`{|}~+<=>`), other symbols after them by
//!   code point.
//! - Letters compare without case and diacritics, by script first (Latin,
//!   Greek, Cyrillic, other alphabets, kana, Hebrew, Arabic, Devanagari,
//!   Hangul, Han), then by the folded letter. Folding: compatibility
//!   decomposition without marks (`é` → `e`, `ｒ` → `r`, `ﬁ` → `fi`), lower
//!   case, and the letters without a decomposition that Everything expands:
//!   `æ` → `ae`, `œ` → `oe`, `ø` → `o`, `ł` → `l`, `đ` and `ð` → `d`, `ß` and
//!   `ẞ` → `ss`, `ı` → `i`, `þ` → `th`, `ħ` → `h`, `ŀ` → `l`, `ς` → `σ`.
//!   Hangul syllables stay whole.
//! - Other characters decompose like letters (the ideographic space is a
//!   space, full-width punctuation the ASCII sign).
//!
//! Names equal in this order are ordered by their folder path (Everything's
//! "Name, then Path"), by the caller.

use std::cmp::Ordering;
use unicode_normalization::char::{decompose_compatible, is_combining_mark};

/// Compares two names (WTF-8) in Everything's collation. Different names
/// can be equal (`Report` and `report`, `re-port` and `report`).
pub fn collate(a: &[u8], b: &[u8]) -> Ordering {
    if a.is_ascii() && b.is_ascii() {
        return compare(ascii_units(a), ascii_units(b));
    }
    let a = String::from_utf8_lossy(a);
    let b = String::from_utf8_lossy(b);
    compare(Units::new(&a), Units::new(&b))
}

/// Appends the collation key of `name` (WTF-8) to `out`: two keys compared
/// byte by byte (a key before the longer keys it begins) are in exactly
/// [`collate`]'s order, equal for equal names. Sorting by key does the
/// folding once per name instead of once per comparison.
///
/// Each unit that is not ignored becomes a self-delimiting code, so codes
/// at the same place compare like the units ([`compare`]):
///
/// | First byte | Unit | Rest |
/// |---|---|---|
/// | `00`–`1F` | ASCII symbol, by its rank in [`SYMBOLS`] | |
/// | `20` | other symbol | rank ([`push_number`]) |
/// | `21` | digit run | significant digits' count, then the digits |
/// | `22` | Latin letter below `a` | code point |
/// | `23`–`3C` | `a` to `z` | |
/// | `3D` | Latin letter above `z` | code point |
/// | `3E`–`46` | letter of the scripts after Latin | code point |
/// | `47` | pictograph | code point |
///
/// Two digit runs of the same length are as long in the key, so the codes
/// after them stay aligned.
pub fn collation_key(name: &[u8], out: &mut Vec<u8>) {
    if name.is_ascii() {
        encode(ascii_units(name), out);
    } else {
        encode(Units::new(&String::from_utf8_lossy(name)), out);
    }
}

const KEY_SYMBOL: u8 = 0x20;
const KEY_DIGITS: u8 = 0x21;
const KEY_LATIN_LOW: u8 = 0x22;
const KEY_A: u8 = 0x23;
const KEY_LATIN_HIGH: u8 = KEY_A + 26;
const KEY_PICTOGRAPH: u8 = KEY_LATIN_HIGH + 10;

fn encode(units: impl Iterator<Item = char>, out: &mut Vec<u8>) {
    let mut units = units.peekable();
    while let Some(c) = units.next() {
        if c == IGNORED {
            continue;
        }
        if c.is_ascii_digit() {
            // The significant digits, then the header moved before them.
            let start = out.len();
            let mut digit = Some(c);
            while let Some(d) = digit {
                if d != '0' || out.len() > start {
                    out.push(d as u8);
                }
                digit = units.next_if(char::is_ascii_digit);
            }
            let count = out.len() - start;
            let header = out.len();
            out.push(KEY_DIGITS);
            push_number(u32::try_from(count).unwrap_or(u32::MAX), out);
            let header_len = out.len() - header;
            out[start..].rotate_right(header_len);
            continue;
        }
        match class(c) {
            Class::Symbol => match symbol_rank(c) {
                r @ 0..0x20 => out.push(r as u8),
                r => {
                    out.push(KEY_SYMBOL);
                    push_number(r, out);
                }
            },
            Class::Letter => match (script_rank(c), c) {
                (0, 'a'..='z') => out.push(KEY_A + (c as u8 - b'a')),
                (0, ..'a') => {
                    out.push(KEY_LATIN_LOW);
                    push_number(c as u32, out);
                }
                (script, _) => {
                    out.push(KEY_LATIN_HIGH + script);
                    push_number(c as u32, out);
                }
            },
            Class::Pictograph => {
                out.push(KEY_PICTOGRAPH);
                push_number(c as u32, out);
            }
            // Digits are runs (above).
            Class::Digit => unreachable!("digit outside a run"),
        }
    }
}

/// Appends `v` in an order-preserving, self-delimiting form: 1 byte below
/// 2^7, 2 below 2^14, 3 below 2^21, else 5.
fn push_number(v: u32, out: &mut Vec<u8>) {
    let b = v.to_be_bytes();
    if v < 0x80 {
        out.push(b[3]);
    } else if v < 0x4000 {
        out.extend_from_slice(&[0x80 | b[2], b[3]]);
    } else if v < 0x20_0000 {
        out.extend_from_slice(&[0xC0 | b[1], b[2], b[3]]);
    } else {
        out.push(0xE0);
        out.extend_from_slice(&b);
    }
}

/// Ignored characters become `IGNORED`: they are skipped, but they still
/// end a digit run (`2015-01` is two numbers).
const IGNORED: char = '\0';

fn ascii_units(s: &[u8]) -> impl Iterator<Item = char> + Clone + '_ {
    s.iter().map(|&b| match b {
        b'-' | b'\'' => IGNORED,
        _ => char::from(b.to_ascii_lowercase()),
    })
}

/// The folded characters of a non-ASCII name.
#[derive(Clone)]
struct Units<'a> {
    chars: std::str::Chars<'a>,
    buf: [char; 18],
    len: u8,
    pos: u8,
}

impl<'a> Units<'a> {
    fn new(s: &'a str) -> Self {
        Self {
            chars: s.chars(),
            buf: ['\0'; 18],
            len: 0,
            pos: 0,
        }
    }

    fn push(&mut self, c: char) {
        if usize::from(self.len) < self.buf.len() {
            self.buf[usize::from(self.len)] = c;
            self.len += 1;
        }
    }

    /// Fills the buffer with the folded form of `c`.
    fn expand(&mut self, c: char) {
        self.len = 0;
        self.pos = 0;
        if c.is_ascii() {
            self.push(if c == '-' || c == '\'' {
                IGNORED
            } else {
                c.to_ascii_lowercase()
            });
            return;
        }
        if matches!(c, '\u{2010}' | '\u{2011}' | '\u{2013}' | '\u{2014}') {
            self.push(IGNORED);
            return;
        }
        if is_combining_mark(c) {
            return;
        }
        if ('\u{AC00}'..='\u{D7A3}').contains(&c) {
            self.push(c);
            return;
        }
        if c.is_alphabetic() {
            let mut lower = c.to_lowercase();
            let first = lower.next().unwrap_or(c);
            if let Some(s) = special(first) {
                s.chars().for_each(|d| self.push(d));
                return;
            }
            for l in std::iter::once(first).chain(lower) {
                decompose_compatible(l, |d| {
                    if !is_combining_mark(d) {
                        for e in d.to_lowercase() {
                            self.push(special(e).and_then(|s| s.chars().next()).unwrap_or(e));
                        }
                    }
                });
            }
            return;
        }
        decompose_compatible(c, |d| {
            if !is_combining_mark(d) {
                self.push(if d.is_ascii() {
                    d.to_ascii_lowercase()
                } else {
                    d
                });
            }
        });
    }
}

impl Iterator for Units<'_> {
    type Item = char;

    fn next(&mut self) -> Option<char> {
        while self.pos >= self.len {
            let c = self.chars.next()?;
            self.expand(c);
        }
        let c = self.buf[usize::from(self.pos)];
        self.pos += 1;
        Some(c)
    }
}

/// Letters Everything expands that have no decomposition (lower case in).
fn special(c: char) -> Option<&'static str> {
    Some(match c {
        'æ' => "ae",
        'œ' => "oe",
        'ø' => "o",
        'ł' | 'ŀ' => "l",
        'đ' | 'ð' => "d",
        'ß' | 'ẞ' => "ss",
        'ı' => "i",
        'þ' => "th",
        'ħ' => "h",
        'ς' => "σ",
        _ => return None,
    })
}

/// Character classes in sort order.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Class {
    Symbol,
    Digit,
    Letter,
    Pictograph,
}

fn class(c: char) -> Class {
    if c.is_ascii_digit() {
        Class::Digit
    } else if c.is_alphabetic() {
        Class::Letter
    } else if matches!(c as u32, 0x2600..=0x27BF | 0x2B00..=0x2BFF | 0x1_F000..=0x1_FAFF) {
        Class::Pictograph
    } else {
        Class::Symbol
    }
}

/// ASCII symbols in Windows' order.
const SYMBOLS: &[u8] = b" !\"#$%&()*,./:;?@[\\]^_`{|}~+<=>";

/// The rank in [`SYMBOLS`] per ASCII character, `u8::MAX` for the others.
const SYMBOL_RANKS: [u8; 128] = {
    let mut ranks = [u8::MAX; 128];
    let mut i = 0;
    while i < SYMBOLS.len() {
        ranks[SYMBOLS[i] as usize] = i as u8;
        i += 1;
    }
    ranks
};

fn symbol_rank(c: char) -> u32 {
    match SYMBOL_RANKS.get(c as usize) {
        Some(&r) if r != u8::MAX => u32::from(r),
        _ => 0x100 + c as u32,
    }
}

/// Script order of letters: Latin, Greek, Cyrillic, other alphabets, kana,
/// Hebrew, Arabic, Devanagari, Hangul, Han.
fn script_rank(c: char) -> u8 {
    match c as u32 {
        0..=0x024F | 0x1E00..=0x1EFF | 0x2C60..=0x2C7F | 0xA720..=0xA7FF => 0,
        0x0370..=0x03FF | 0x1F00..=0x1FFF => 1,
        0x0400..=0x052F | 0x1C80..=0x1C8F | 0x2DE0..=0x2DFF | 0xA640..=0xA69F => 2,
        0x3040..=0x30FF | 0x31F0..=0x31FF | 0xFF66..=0xFF9F => 4,
        0x0590..=0x05FF | 0xFB1D..=0xFB4F => 5,
        0x0600..=0x06FF | 0x0750..=0x077F | 0x08A0..=0x08FF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF => {
            6
        }
        0x0900..=0x097F => 7,
        0x1100..=0x11FF | 0x3130..=0x318F | 0xAC00..=0xD7AF => 8,
        0x2E80..=0x2FDF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x2_0000.. => 9,
        _ => 3,
    }
}

/// The next character that is not ignored, and the position before it.
fn next_unit<I: Iterator<Item = char> + Clone>(it: &mut I) -> (I, Option<char>) {
    loop {
        let before = it.clone();
        match it.next() {
            Some(IGNORED) => {}
            c => return (before, c),
        }
    }
}

fn compare<I: Iterator<Item = char> + Clone>(mut x: I, mut y: I) -> Ordering {
    loop {
        let (xs, c) = next_unit(&mut x);
        let (ys, d) = next_unit(&mut y);
        let (c, d) = match (c, d) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(c), Some(d)) => (c, d),
        };
        if c.is_ascii_digit() && d.is_ascii_digit() {
            let o = compare_numbers(xs, ys, &mut x, &mut y);
            if o != Ordering::Equal {
                return o;
            }
            continue;
        }
        let (cc, cd) = (class(c), class(d));
        let o = cc.cmp(&cd).then_with(|| match cc {
            Class::Symbol => symbol_rank(c).cmp(&symbol_rank(d)),
            Class::Letter => script_rank(c)
                .cmp(&script_rank(d))
                .then((c as u32).cmp(&(d as u32))),
            Class::Digit | Class::Pictograph => (c as u32).cmp(&(d as u32)),
        });
        if o != Ordering::Equal {
            return o;
        }
    }
}

/// Compares the digit runs starting at `xs` and `ys` by value and leaves
/// `x` and `y` after them.
fn compare_numbers<I: Iterator<Item = char> + Clone>(
    xs: I,
    ys: I,
    x: &mut I,
    y: &mut I,
) -> Ordering {
    let run = |s: I| {
        let mut it = s.clone();
        let mut zeros = 0usize;
        let mut len = 0usize;
        let mut rest = s;
        while let Some(c) = it.clone().next().filter(char::is_ascii_digit) {
            it.next();
            if len == 0 && c == '0' {
                zeros += 1;
            } else {
                len += 1;
            }
        }
        // `rest` at the first significant digit.
        for _ in 0..zeros {
            rest.next();
        }
        (len, rest, it)
    };
    let (lx, mut dx, after_x) = run(xs);
    let (ly, mut dy, after_y) = run(ys);
    *x = after_x;
    *y = after_y;
    lx.cmp(&ly).then_with(|| {
        for _ in 0..lx {
            let o = dx.next().cmp(&dy.next());
            if o != Ordering::Equal {
                return o;
            }
        }
        Ordering::Equal
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn key(name: &str) -> Vec<u8> {
        let mut out = Vec::new();
        collation_key(name.as_bytes(), &mut out);
        out
    }

    /// Pieces of names: ASCII, digit runs with leading zeros, hyphens and
    /// other ignored characters, letters of several scripts with and without
    /// decompositions, marks, symbols, emoji.
    fn piece() -> impl Strategy<Value = String> {
        prop_oneof![
            "[a-zA-Z]{1,3}",
            "[0-9]{1,4}",
            "0{1,3}[0-9]{0,2}",
            prop::sample::select(vec![
                "-", "'", " ", ".", "_", "+", "~", "!", "(", "\u{1}", "\u{7f}", "\u{2010}",
                "\u{2013}", "\u{2014}", "\u{3000}", "\u{301}", "\u{308}", "\u{fe0f}",
            ])
            .prop_map(str::to_owned),
            prop::sample::select(vec![
                "é", "É", "ß", "ẞ", "æ", "Œ", "ø", "ł", "đ", "ð", "ı", "þ", "ħ", "ŀ", "ǅ", "ﬁ",
                "ｒ", "ª", "ŋ", "ɐ", "ə", "ḁ", "ꜳ", "Ω", "ς", "σ", "ά", "ж", "Ё", "ա", "ქ", "カ",
                "ｶ", "ア", "ש", "م", "ﻡ", "न", "자", "ㄱ", "文", "件", "𠀀", "²", "①", "½", "٣",
                "€", "§", "©", "™", "😀", "☃", "⭐", "🀄", "\u{fffd}",
            ])
            .prop_map(str::to_owned),
            any::<char>().prop_map(String::from),
        ]
    }

    fn name() -> impl Strategy<Value = String> {
        prop::collection::vec(piece(), 0..6).prop_map(|p| p.concat())
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(4096))]

        #[test]
        fn key_order_is_collate_order(a in name(), b in name()) {
            prop_assert_eq!(
                key(&a).cmp(&key(&b)),
                collate(a.as_bytes(), b.as_bytes()),
                "{:?} vs {:?}", a, b
            );
        }

        /// Names that share a start, so the comparison goes past it.
        #[test]
        fn key_order_is_collate_order_after_a_shared_start(
            s in name(),
            a in name(),
            b in name(),
        ) {
            let (a, b) = (format!("{s}{a}"), format!("{s}{b}"));
            prop_assert_eq!(
                key(&a).cmp(&key(&b)),
                collate(a.as_bytes(), b.as_bytes()),
                "{:?} vs {:?}", a, b
            );
        }
    }

    #[test]
    fn keys_of_unpaired_surrogates_follow_collate() {
        // WTF-8 of U+D800 (read as replacement characters).
        let lone = [b'a', 0xED, 0xA0, 0x80];
        let mut k = Vec::new();
        collation_key(&lone, &mut k);
        for other in [
            "a",
            "a\u{fffd}",
            "a\u{fffd}\u{fffd}\u{fffd}",
            "a\u{fffd}b",
            "ab",
        ] {
            assert_eq!(
                k.cmp(&key(other)),
                collate(&lone, other.as_bytes()),
                "{other:?}"
            );
        }
    }

    fn sorted(names: &[&str]) -> Vec<String> {
        let mut v: Vec<&str> = names.to_vec();
        v.sort_by(|a, b| collate(a.as_bytes(), b.as_bytes()).then(a.cmp(b)));
        v.into_iter().map(str::to_owned).collect()
    }

    #[test]
    fn numbers_compare_by_value() {
        assert_eq!(
            sorted(&[
                "file10",
                "file9",
                "file09",
                "file1",
                "7.0.11249",
                "7.0.1801"
            ]),
            [
                "7.0.1801",
                "7.0.11249",
                "file1",
                "file09",
                "file9",
                "file10"
            ]
        );
        assert_eq!(collate(b"a007", b"a7"), Ordering::Equal);
        assert_eq!(collate(b"{9FCA}", b"{19A0}"), Ordering::Less);
    }

    #[test]
    fn hyphens_and_apostrophes_are_ignored() {
        assert_eq!(collate(b"re-port", b"report"), Ordering::Equal);
        assert_eq!(collate(b"it's", b"its"), Ordering::Equal);
        assert_eq!(
            collate("re\u{2013}port".as_bytes(), b"report"),
            Ordering::Equal
        );
        assert_eq!(collate(b"accountMedia", b"account-Summer"), Ordering::Less);
        // A hyphen still ends a number.
        assert_eq!(
            collate(b"shot 2015-01-01 1998", b"shot 2016"),
            Ordering::Less
        );
    }

    #[test]
    fn symbols_digits_letters_pictographs() {
        assert_eq!(
            sorted(&[
                "audio-layout",
                "audio176",
                "audio_Export",
                "audio+x",
                "audio x"
            ]),
            [
                "audio x",
                "audio_Export",
                "audio+x",
                "audio176",
                "audio-layout"
            ]
        );
        assert_eq!(collate("a\u{1F600}".as_bytes(), b"az"), Ordering::Greater);
        assert_eq!(collate(b"a.b", b"a b"), Ordering::Greater);
    }

    #[test]
    fn letters_fold_case_diacritics_and_expansions() {
        assert_eq!(collate(b"Report", b"report"), Ordering::Equal);
        assert_eq!(collate("café".as_bytes(), b"CAFE"), Ordering::Equal);
        assert_eq!(collate("cafe\u{301}".as_bytes(), b"cafe"), Ordering::Equal);
        assert_eq!(
            collate("ｒｅｐｏｒｔ".as_bytes(), b"report"),
            Ordering::Equal
        );
        assert_eq!(collate("Straße".as_bytes(), b"strasse"), Ordering::Equal);
        assert_eq!(collate("Ærø".as_bytes(), b"aero"), Ordering::Equal);
        assert_eq!(collate("Ærø.ts".as_bytes(), b"agenda"), Ordering::Less);
        assert_eq!(collate("łódź".as_bytes(), b"lodz"), Ordering::Equal);
        assert_eq!(collate("ıstanbul".as_bytes(), b"istanbul"), Ordering::Equal);
        assert_eq!(
            collate("ΣΊΣΥΦΟΣ".as_bytes(), "σίσυφος".as_bytes()),
            Ordering::Equal
        );
        assert_eq!(collate("ǅungla".as_bytes(), b"dzungla"), Ordering::Equal);
        assert_eq!(
            collate("re\u{3000}port".as_bytes(), b"re port"),
            Ordering::Equal
        );
    }

    #[test]
    fn scripts_in_order() {
        let names = [
            "zz",
            "αβ",
            "де",
            "カタ",
            "שלום",
            "مرحبا",
            "नमस्ते",
            "자료",
            "文件",
        ];
        let mut shuffled = names.to_vec();
        shuffled.reverse();
        assert_eq!(sorted(&shuffled), names);
    }
}
