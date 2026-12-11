//! Parser and resolver tests, one group per grammar rule (PARITY ids).

use super::*;
use crate::query::lex::{Modifier, ModifierKind as K};

fn p(text: &str) -> Ast {
    parse(text, &SearchOptions::default())
}

fn e(text: &str) -> Expr {
    p(text).expr
}

fn t(text: &str) -> Expr {
    Expr::Term(Term {
        modifiers: vec![],
        text: text.into(),
        quoted: false,
    })
}

fn tm(mods: &[(K, bool)], text: &str) -> Expr {
    Expr::Term(Term {
        modifiers: mods
            .iter()
            .map(|&(kind, on)| Modifier { kind, on })
            .collect(),
        text: text.into(),
        quoted: false,
    })
}

fn q(text: &str) -> Expr {
    Expr::Term(Term {
        modifiers: vec![],
        text: text.into(),
        quoted: true,
    })
}

fn and(xs: Vec<Expr>) -> Expr {
    Expr::And(xs)
}

fn or(xs: Vec<Expr>) -> Expr {
    Expr::Or(xs)
}

fn not(x: Expr) -> Expr {
    Expr::Not(Box::new(x))
}

fn group(x: Expr) -> Expr {
    Expr::Group {
        modifiers: vec![],
        expr: Box::new(x),
    }
}

#[test]
fn syn_002_space_is_and() {
    assert_eq!(e("a b  c"), and(vec![t("a"), t("b"), t("c")]));
    assert_eq!(e("  a  "), t("a"));
}

#[test]
fn syn_003_bar_is_or_and_spaces_around_it_are_ignored() {
    assert_eq!(e("a|b"), or(vec![t("a"), t("b")]));
    assert_eq!(e("a | b"), or(vec![t("a"), t("b")]));
    assert_eq!(e("a |b| c"), or(vec![t("a"), t("b"), t("c")]));
    // A dangling bar has an empty operand, which matches everything
    // (M3.2c, as Everything); doubled bars are one.
    assert_eq!(e("a |"), or(vec![t("a"), Expr::Empty]));
    assert_eq!(e("| a"), or(vec![Expr::Empty, t("a")]));
    assert_eq!(e("a || b"), or(vec![t("a"), t("b")]));
    assert_eq!(e("|"), Expr::Empty);
}

#[test]
fn syn_004_not() {
    assert_eq!(e("!a"), not(t("a")));
    assert_eq!(e("a !b"), and(vec![t("a"), not(t("b"))]));
    assert_eq!(e("!<a b>"), not(group(and(vec![t("a"), t("b")]))));
    assert_eq!(e("!!a"), t("a"));
    // A `!` with white space after it negates the empty term (M3.2c).
    assert_eq!(e("! a"), and(vec![not(Expr::Empty), t("a")]));
    assert_eq!(e("!a|b"), or(vec![not(t("a")), t("b")]));
    // Only at the start of a term; elsewhere `!` is literal.
    assert_eq!(e("a!b"), t("a!b"));
    // A dangling `!` matches nothing (M3.2c, as Everything).
    assert_eq!(e("a !"), and(vec![t("a"), not(Expr::Empty)]));
    assert_eq!(e("!"), not(Expr::Empty));
}

#[test]
fn syn_005_groups() {
    assert_eq!(
        e("<a|b> c"),
        and(vec![group(or(vec![t("a"), t("b")])), t("c")])
    );
    assert_eq!(e("<<a>>"), group(group(t("a"))));
    assert_eq!(e("<>"), group(Expr::Empty));
    // `<` starts a group even inside a word.
    assert_eq!(e("a<b>"), and(vec![t("a"), group(t("b"))]));
    // Malformed: a missing `>` closes at the end; a stray `>` is literal.
    assert_eq!(e("<a b"), group(and(vec![t("a"), t("b")])));
    assert_eq!(e("a>"), t("a>"));
    assert_eq!(e(">"), t(">"));
}

#[test]
fn syn_006_quotes() {
    assert_eq!(e("\"a b\""), q("a b"));
    assert_eq!(e("\"a|b\""), q("a|b"));
    assert_eq!(e("\"<a>\""), q("<a>"));
    assert_eq!(e("\"!a\""), q("!a"));
    assert_eq!(e("foo\" bar\"baz"), q("foo barbaz"));
    // Unterminated: runs to the end.
    assert_eq!(e("\"a b"), q("a b"));
    // An empty quoted term.
    assert_eq!(e("\"\""), q(""));
    // Quotes stop a modifier name being recognised.
    assert_eq!(e("\"case:\"a"), q("case:a"));
    // PATH-007
    assert_eq!(e("\"c:\\program files\\\""), q("c:\\program files\\"));
}

#[test]
fn syn_007_008_precedence() {
    assert_eq!(e("a b | c"), and(vec![t("a"), or(vec![t("b"), t("c")])]));
    let and_first = SearchOptions {
        precedence: Precedence::AndFirst,
        ..SearchOptions::default()
    };
    assert_eq!(
        parse("a b | c", &and_first).expr,
        or(vec![and(vec![t("a"), t("b")]), t("c")])
    );
    assert_eq!(
        parse("a | b c | d", &and_first).expr,
        or(vec![t("a"), and(vec![t("b"), t("c")]), t("d")])
    );
    assert_eq!(
        parse("| a |", &and_first).expr,
        or(vec![Expr::Empty, t("a"), Expr::Empty])
    );
}

#[test]
fn syn_010_literal_operators() {
    // Off by default: the words are text.
    assert_eq!(e("a OR b"), and(vec![t("a"), t("OR"), t("b")]));
    let lit = SearchOptions {
        allow_literal_operators: true,
        ..SearchOptions::default()
    };
    let pl = |s: &str| parse(s, &lit).expr;
    assert_eq!(pl("a OR b"), or(vec![t("a"), t("b")]));
    assert_eq!(pl("a AND b"), and(vec![t("a"), t("b")]));
    assert_eq!(pl("NOT a"), not(t("a")));
    assert_eq!(
        pl("a AND NOT b OR c"),
        and(vec![t("a"), or(vec![not(t("b")), t("c")])])
    );
    // Only upper case, only whole words; quotes escape them.
    assert_eq!(pl("a or b"), and(vec![t("a"), t("or"), t("b")]));
    assert_eq!(pl("ORANGE"), t("ORANGE"));
    assert_eq!(pl("\"OR\""), q("OR"));
}

#[test]
fn syn_012_no_excl() {
    assert_eq!(e("no-!:!a"), tm(&[(K::ExclOperator, false)], "!a"));
    let a = p("?no-!: !a");
    assert_eq!(a.expr, t("!a"));
    assert_eq!(
        a.globals,
        vec![Modifier {
            kind: K::ExclOperator,
            on: false
        }]
    );
    // Inside a group with the modifier, `!` is literal.
    assert_eq!(
        e("no-!:<!a>"),
        Expr::Group {
            modifiers: vec![Modifier {
                kind: K::ExclOperator,
                on: false
            }],
            expr: Box::new(t("!a")),
        }
    );
}

#[test]
fn syn_015_019_modifier_names() {
    assert_eq!(e("case:a"), tm(&[(K::Case, true)], "a"));
    assert_eq!(e("CASE:a"), tm(&[(K::Case, true)], "a"));
    assert_eq!(e("no-case:a"), tm(&[(K::Case, false)], "a"));
    assert_eq!(e("nocase:a"), tm(&[(K::Case, false)], "a"));
    assert_eq!(e("whole-words:a"), tm(&[(K::WholeWords, true)], "a"));
    assert_eq!(e("wholewords:a"), tm(&[(K::WholeWords, true)], "a"));
    assert_eq!(
        e("case:ww:a"),
        tm(&[(K::Case, true), (K::WholeWords, true)], "a")
    );
    assert_eq!(e("\\:a"), tm(&[(K::Path, true)], "a"));
    assert_eq!(e("^:a"), tm(&[(K::StartWith, true)], "a"));
    assert_eq!(e("$:a"), tm(&[(K::EndWith, true)], "a"));
    assert_eq!(e("file:"), tm(&[(K::File, true)], ""));
    // Unknown names are literal text, as are drive letters.
    assert_eq!(e("sizes:>1gb"), t("sizes:>1gb"));
    assert_eq!(e("c:"), t("c:"));
    assert_eq!(e("c:\\windows"), t("c:\\windows"));
    assert_eq!(e(":a"), t(":a"));
    // A modifier stops being recognised after the text starts.
    assert_eq!(e("case:a:b"), tm(&[(K::Case, true)], "a:b"));
    // `!` goes before modifiers; after them it is text.
    assert_eq!(e("!case:a"), not(tm(&[(K::Case, true)], "a")));
    assert_eq!(e("case:!a"), tm(&[(K::Case, true)], "!a"));
}

#[test]
fn syn_016_star_makes_the_rest_literal() {
    assert_eq!(e("regex*:a b|c <d>"), tm(&[(K::Regex, true)], "a b|c <d>"));
    assert_eq!(
        e("x case*:\"a\" !b"),
        and(vec![t("x"), tm(&[(K::Case, true)], "\"a\" !b")])
    );
}

#[test]
fn syn_018_global_modifiers() {
    let a = p("?case: a");
    assert_eq!(a.expr, t("a"));
    assert_eq!(
        a.globals,
        vec![Modifier {
            kind: K::Case,
            on: true
        }]
    );
    let a = p("?case:a b");
    assert_eq!(a.expr, and(vec![t("a"), t("b")]));
    assert_eq!(a.globals.len(), 1);
    // A standalone global is not an OR operand.
    let a = p("a | ?ww: b");
    assert_eq!(a.expr, or(vec![t("a"), t("b")]));
    // `?` before something that is not a modifier is a wildcard.
    assert_eq!(e("?a"), t("?a"));
}

#[test]
fn syn_020_modifiers_on_groups() {
    assert_eq!(
        e("case:<a|b>"),
        Expr::Group {
            modifiers: vec![Modifier {
                kind: K::Case,
                on: true
            }],
            expr: Box::new(or(vec![t("a"), t("b")])),
        }
    );
}

#[test]
fn mod_019_regex_consumes_bar() {
    assert_eq!(
        e("regex:a|b c"),
        and(vec![tm(&[(K::Regex, true)], "a|b"), t("c")])
    );
    assert_eq!(e("regex:(a|b)"), tm(&[(K::Regex, true)], "(a|b)"));
    assert_eq!(
        e("regex:\"a b\""),
        Expr::Term(Term {
            modifiers: vec![Modifier {
                kind: K::Regex,
                on: true
            }],
            text: "a b".into(),
            quoted: true,
        })
    );
    // Inside a group, `>` still closes it.
    assert_eq!(
        e("<regex:a|b> c"),
        and(vec![group(tm(&[(K::Regex, true)], "a|b")), t("c")])
    );
    // A regex group lexes its terms as regex.
    assert_eq!(
        e("regex:<a|b c>"),
        Expr::Group {
            modifiers: vec![Modifier {
                kind: K::Regex,
                on: true
            }],
            expr: Box::new(and(vec![t("a|b"), t("c")])),
        }
    );
    // A global regex applies to the terms after it.
    assert_eq!(p("?regex: a|b").expr, t("a|b"));
}

#[test]
fn deep_nesting_does_not_overflow() {
    let deep = "<".repeat(10_000) + "a";
    let _ = p(&deep);
    let nots = "!".repeat(10_001) + "a";
    assert_eq!(e(&nots), not(t("a")));
}

// ----- resolution ------------------------------------------------------------

fn r(text: &str) -> Node {
    r_with(text, &SearchOptions::default())
}

fn r_with(text: &str, o: &SearchOptions) -> Node {
    resolve(&parse(text, o), o)
}

fn spec(text: &str) -> TextSpec {
    TextSpec {
        text: text.into(),
        ..TextSpec::default()
    }
}

#[test]
fn resolve_defaults() {
    assert_eq!(r("abc"), Node::Text(spec("abc")));
    assert_eq!(r(""), Node::All);
    assert_eq!(r("\"\""), Node::All);
}

#[test]
fn resolve_options_and_overrides() {
    let o = SearchOptions {
        match_case: true,
        match_whole_word: true,
        match_path: true,
        match_diacritics: true,
        ..SearchOptions::default()
    };
    let s = TextSpec {
        match_case: true,
        whole_words: true,
        path: true,
        match_diacritics: true,
        ..spec("a")
    };
    assert_eq!(r_with("a", &o), Node::Text(s.clone()));
    assert_eq!(
        r_with("nocase:noww:nopath:no-diacritics:a", &o),
        Node::Text(spec("a"))
    );
    // Term beats group beats global.
    assert_eq!(
        r("?case: nocase:<case:a b>"),
        Node::And(vec![
            Node::Text(TextSpec {
                match_case: true,
                ..spec("a")
            }),
            Node::Text(spec("b")),
        ])
    );
    // A global also applies to terms before it.
    assert_eq!(
        r("a ?case:"),
        Node::Text(TextSpec {
            match_case: true,
            ..spec("a")
        })
    );
}

#[test]
fn resolve_anchors_and_wildcards() {
    assert_eq!(
        r("*.mp3"),
        Node::Text(TextSpec {
            wildcards: true,
            anchor_start: true,
            anchor_end: true,
            ..spec("*.mp3")
        })
    );
    let anywhere = SearchOptions {
        match_whole_filename_with_wildcards: false,
        ..SearchOptions::default()
    };
    assert_eq!(
        r_with("*.mp3", &anywhere),
        Node::Text(TextSpec {
            wildcards: true,
            ..spec("*.mp3")
        })
    );
    assert_eq!(r("no-wildcards:*.mp3"), Node::Text(spec("*.mp3")));
    let off = SearchOptions {
        wildcards: false,
        ..SearchOptions::default()
    };
    assert_eq!(r_with("a?", &off), Node::Text(spec("a?")));
    assert_eq!(
        r("whole:a"),
        Node::Text(TextSpec {
            anchor_start: true,
            anchor_end: true,
            ..spec("a")
        })
    );
    assert_eq!(
        r("^:a"),
        Node::Text(TextSpec {
            anchor_start: true,
            ..spec("a")
        })
    );
    assert_eq!(
        r("endwith:a"),
        Node::Text(TextSpec {
            anchor_end: true,
            ..spec("a")
        })
    );
}

#[test]
fn resolve_paths_and_drives() {
    assert_eq!(
        r("\\downloads"),
        Node::Text(TextSpec {
            path: true,
            ..spec("\\downloads")
        })
    );
    assert_eq!(r("no-path:\\x"), Node::Text(spec("\\x")));
    assert_eq!(r("d:"), Node::Drive('D'));
    assert_eq!(r("\"D:\""), Node::Drive('D'));
    assert_eq!(r("!e:"), Node::Not(Box::new(Node::Drive('E'))));
    assert_eq!(r("1:"), Node::Text(spec("1:")));
    // A regex matches the path when it contains an escaped backslash.
    assert_eq!(
        r("regex:a\\\\b"),
        Node::Text(TextSpec {
            regex: true,
            path: true,
            ..spec("a\\\\b")
        })
    );
    assert_eq!(
        r("regex:a\\db"),
        Node::Text(TextSpec {
            regex: true,
            ..spec("a\\db")
        })
    );
}

#[test]
fn resolve_kind_filters() {
    use KindFilter::*;
    assert_eq!(r("file:"), Node::Kind(Files));
    assert_eq!(r("folder:"), Node::Kind(Folders));
    assert_eq!(
        r("files:a"),
        Node::And(vec![Node::Kind(Files), Node::Text(spec("a"))])
    );
    assert_eq!(r("nofileonly:a"), Node::Text(spec("a")));
    assert_eq!(
        r("file:<!a>"),
        Node::And(vec![
            Node::Kind(Files),
            Node::Not(Box::new(Node::Text(spec("a"))))
        ])
    );
    assert_eq!(r("!file:"), Node::Not(Box::new(Node::Kind(Files))));
    assert_eq!(
        r("?folder: a"),
        Node::And(vec![Node::Kind(Folders), Node::Text(spec("a"))])
    );
}

fn f(mods: &[(K, bool)], function: Function, value: &str, quoted: bool) -> Expr {
    Expr::Function(FunctionTerm {
        modifiers: mods
            .iter()
            .map(|&(kind, on)| Modifier { kind, on })
            .collect(),
        function,
        value: value.into(),
        quoted,
    })
}

#[test]
fn function_terms() {
    // FN-001 to FN-003, FN-010, FN-042, FN-060; values start with
    // comparison characters and read `<` literally.
    assert_eq!(e("size:>1gb"), f(&[], Function::Size, ">1gb", false));
    assert_eq!(
        e("Date-Modified:today"),
        f(&[], Function::DateModified, "today", false)
    );
    assert_eq!(e("size:<1mb"), f(&[], Function::Size, "<1mb", false));
    assert_eq!(e("size:"), f(&[], Function::Size, "", false));
    assert_eq!(
        e("dm:\"2024-01-01 10:00\""),
        f(&[], Function::DateModified, "2024-01-01 10:00", true)
    );
    assert_eq!(
        e("case:ext:TXT"),
        f(&[(K::Case, true)], Function::Ext, "TXT", false)
    );
    assert_eq!(
        e("<size:>1mb ext:txt>"),
        Expr::Group {
            modifiers: vec![],
            expr: Box::new(Expr::And(vec![
                f(&[], Function::Size, ">1mb", false),
                f(&[], Function::Ext, "txt", false),
            ])),
        }
    );
    assert_eq!(
        e("ext:jpg|png"),
        Expr::Or(vec![f(&[], Function::Ext, "jpg", false), t("png")])
    );
    assert_eq!(
        e("!attrib:h"),
        not(f(&[], Function::Attributes, "h", false))
    );
    assert_eq!(e("a:size:1"), t("a:size:1"));
}

#[test]
fn resolve_functions() {
    let ctx = DateContext::fixed(0x01DB_0000_0000_0000, 0);
    let o = SearchOptions::default();
    let r = |text: &str| resolve_at(&parse(text, &o), &o, &ctx);
    assert!(matches!(
        r("size:1kb"),
        Node::Number { property: NumberProperty::Size, ref values } if values.ranges() == [(1024, 2047)]
    ));
    assert!(matches!(
        r("dc:today"),
        Node::Number {
            property: NumberProperty::DateCreated,
            ..
        }
    ));
    let zero = Node::Number {
        property: NumberProperty::Size,
        values: ValueSet::from_ranges(vec![(0, 0)], false),
    };
    assert_eq!(r("size:abc"), zero, "unreadable: 0");
    assert_eq!(r("attrib:Q"), Node::Nothing);
    assert!(matches!(r("dm:notadate"), Node::Number { .. }));
    assert_eq!(
        r("file:ext:txt"),
        Node::And(vec![
            Node::Kind(KindFilter::Files),
            Node::Extension(ExtTest::list("txt", true, false, false))
        ])
    );
    assert_eq!(
        r("case:ext:TXT"),
        Node::Extension(ExtTest::list("TXT", true, true, false))
    );
}
