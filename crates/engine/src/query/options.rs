//! Search options passed with every query (PARITY section 1.4).

use super::value::DateOrder;

/// How space (AND) and `|` (OR) bind when both appear without `< >`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Precedence {
    /// `a b | c` = `a AND (b OR c)`: Everything's default (SYN-007, INI
    /// `operator_precedence=0`).
    #[default]
    OrFirst,
    /// `a b | c` = `(a AND b) OR c` (SYN-008, INI `operator_precedence=1`).
    AndFirst,
}

/// The search options of one query. They are the window's toggles (Match
/// Case, Match Path ...) and the Options > Search settings; modifiers in the
/// search text override them per term (`case:`, `path:` ...).
///
/// [`Default`] gives Everything's defaults.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SearchOptions {
    /// Match case (Ctrl+I, OPT-001). Default off.
    pub match_case: bool,
    /// Match whole words (Ctrl+B, OPT-002). Default off.
    pub match_whole_word: bool,
    /// Match every term against the full path, not just the name (Ctrl+U,
    /// OPT-003). Default off. Terms containing `\` always match the full path.
    pub match_path: bool,
    /// Match diacritics (Ctrl+M, OPT-004). Default off: `cafe` finds `café`.
    pub match_diacritics: bool,
    /// Match prefix: a match starts at a word edge (OPT-005). Default off.
    pub match_prefix: bool,
    /// Match suffix: a match ends at a word edge (OPT-006). Default off.
    pub match_suffix: bool,
    /// Ignore punctuation in names and terms (OPT-007). Default off.
    pub ignore_punctuation: bool,
    /// Ignore white space in names and terms (OPT-008). Default off.
    pub ignore_whitespace: bool,
    /// The whole search is one regular expression (Search > Enable Regex,
    /// Ctrl+R; OPT-009, RX-002): the same as `regex*:` before the text.
    /// Default off.
    pub regex: bool,
    /// `*` and `?` are wildcards (INI `wildcards`, OPT-010). Default on.
    pub wildcards: bool,
    /// A wildcard term must match the whole name ("Match whole filename when
    /// using wildcards", WC-004). Default on. Off: it matches anywhere (WC-005).
    pub match_whole_filename_with_wildcards: bool,
    /// Operator precedence (SYN-007, SYN-008). Default OR first.
    pub precedence: Precedence,
    /// The words `AND`, `OR` and `NOT` (upper case, unquoted) act as operators
    /// ("Allow literal operators", SYN-010; INI `allow_literal_operators`).
    /// Default off.
    pub allow_literal_operators: bool,
    /// The first day of the week for week values (`thisweek`): 0 = Monday
    /// ... 6 = Sunday. Everything takes it from the Windows locale; the app
    /// does too. Default Monday.
    pub first_day_of_week: u8,
    /// The order of `a/b/c` dates (DATE-007), from the Windows locale in
    /// the app. Default day-month-year.
    pub date_order: DateOrder,
}

impl SearchOptions {
    /// Everything's defaults.
    pub const DEFAULT: Self = Self {
        match_case: false,
        match_whole_word: false,
        match_path: false,
        match_diacritics: false,
        match_prefix: false,
        match_suffix: false,
        ignore_punctuation: false,
        ignore_whitespace: false,
        regex: false,
        wildcards: true,
        match_whole_filename_with_wildcards: true,
        precedence: Precedence::OrFirst,
        allow_literal_operators: false,
        first_day_of_week: 0,
        date_order: DateOrder::DayMonthYear,
    };
}

impl Default for SearchOptions {
    fn default() -> Self {
        Self::DEFAULT
    }
}
