//! Character-level scanning of the search text: term text with quotes,
//! `modifier:` prefixes and the modifier keyword table.
//!
//! The parser ([`super::parse`]) drives the scanner, because how a term is
//! read depends on the modifiers before it: `regex:` makes `|` part of the
//! term (MOD-019), `no-!:` makes `!` literal (SYN-012), `name*:` makes the rest
//! of the query literal (SYN-016). Nothing here fails: text that does not form
//! a known construct is literal text.

use super::value::DatePart;

/// What a modifier changes. M3.1 adds the rest of PARITY section 1.5 here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ModifierKind {
    /// `case:` (MOD-001).
    Case,
    /// `diacritics:`, `diac:` (MOD-002).
    Diacritics,
    /// `whole-words:`, `ww:` (MOD-011).
    WholeWords,
    /// `path:`, `\:` (MOD-007).
    Path,
    /// `whole:`, `wfn:`, `whole-filename:`, `entire:` (MOD-010).
    Whole,
    /// `start-with:`, `^:` (MOD-012).
    StartWith,
    /// `end-with:`, `$:` (MOD-013).
    EndWith,
    /// `regex:` (MOD-019).
    Regex,
    /// `wildcards:` (MOD-021; v1 knows only `*`, `?` and `**`).
    Wildcards,
    /// `file:`, `files:` (MOD-005): files only.
    File,
    /// `folder:`, `folders:` (MOD-006): folders only.
    Folder,
    /// The `!` operator; only its disabled form `no-!:` is spelled (SYN-012).
    ExclOperator,
    /// `metric:` (MOD-026, SIZE-003): size units are powers of 1000.
    Metric,
}

/// A modifier as written: its kind and whether it enables (`case:`) or
/// disables (`no-case:`) it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Modifier {
    /// What it changes.
    pub kind: ModifierKind,
    /// `true` for `case:`, `false` for `no-case:` / `nocase:`.
    pub on: bool,
}

/// Modifier names after [`normalize_name`] (lower case, no dashes). Sorted
/// for binary search.
const MODIFIERS: &[(&str, ModifierKind)] = &[
    ("$", ModifierKind::EndWith),
    ("\\", ModifierKind::Path),
    ("^", ModifierKind::StartWith),
    ("case", ModifierKind::Case),
    ("diac", ModifierKind::Diacritics),
    ("diacritics", ModifierKind::Diacritics),
    ("endwith", ModifierKind::EndWith),
    ("entire", ModifierKind::Whole),
    ("file", ModifierKind::File),
    ("fileonly", ModifierKind::File),
    ("files", ModifierKind::File),
    ("folder", ModifierKind::Folder),
    ("folderonly", ModifierKind::Folder),
    ("folders", ModifierKind::Folder),
    ("metric", ModifierKind::Metric),
    ("path", ModifierKind::Path),
    ("regex", ModifierKind::Regex),
    ("startwith", ModifierKind::StartWith),
    ("wfn", ModifierKind::Whole),
    ("whole", ModifierKind::Whole),
    ("wholefilename", ModifierKind::Whole),
    ("wholeword", ModifierKind::WholeWords),
    ("wholewords", ModifierKind::WholeWords),
    ("wildcards", ModifierKind::Wildcards),
    ("ww", ModifierKind::WholeWords),
];

/// A search function (PARITY 1.10) the engine evaluates. M3.1 adds the rest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Function {
    /// `size:` (FN-010).
    Size,
    /// `date-modified:`, `dm:` (FN-001).
    DateModified,
    /// `date-created:`, `dc:` (FN-002).
    DateCreated,
    /// `date-accessed:`, `da:` (FN-003).
    DateAccessed,
    /// `attributes:`, `attrib:`, `attr:` (FN-060).
    Attributes,
    /// `ext:` (FN-042): a `;` list.
    Ext,
    /// `extension:` (FN-043): one extension.
    Extension,
    /// `name:` (FN-030): a text term on the name.
    Name,
    /// `stem:` (FN-031): a text term on the name without its extension.
    Stem,
    /// `full-path:` (FN-032): a text term on the full path.
    FullPath,
    /// `location:`, `loc:` (FN-033): the parent's path contains the text.
    Location,
    /// `parent:` (FN-034): the parent's path is the value.
    Parent,
    /// `parent-name:` (FN-035).
    ParentName,
    /// `ancestor:` (FN-036): an ancestor's path is the value.
    Ancestor,
    /// `ancestor-name:` (FN-036).
    AncestorName,
    /// `root:` (FN-037): entries without a parent.
    Root,
    /// `child:`, `child-file:`, `child-folder:` (FN-038).
    Child(Kinds),
    /// `descendant:`, `descendant-file:`, `descendant-folder:` (FN-039).
    Descendant(Kinds),
    /// `sibling:`, `sibling-file:`, `sibling-folder:` (FN-040).
    Sibling(Kinds),
    /// `empty:` (FN-041): folders without children.
    Empty,
    /// `name-length:`, `namelen:`, `len:` (FN-012, D-002).
    NameLength,
    /// `full-path-length:`, `fullpathlen:` (FN-013).
    PathLength,
    /// `parent-count:`, `depth:`, `parents:` (FN-016).
    Depth,
    /// `child-count:` and the file and folder forms (FN-014).
    ChildCount(Kinds),
    /// `descendant-count:` and the file and folder forms (FN-015).
    DescendantCount(Kinds),
    /// `dmyear:`, `date-modified-year:` ... (FN-001 to FN-003, DATE-015):
    /// a part of a date.
    DatePart(DateColumn, DatePart),
    /// `file-id:`, `frn:` (FN-046).
    FileId,
    /// `parent-file-id:`, `parentfrn:` (FN-046).
    ParentFileId,
}

/// The date column a date-part function reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DateColumn {
    /// Date modified.
    Modified,
    /// Date created.
    Created,
    /// Date accessed.
    Accessed,
}

/// Which entries a tree function counts or tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kinds {
    /// Files and folders.
    All,
    /// Files only.
    Files,
    /// Folders only.
    Folders,
}

/// Function names after [`normalize_name`]. Sorted for binary search.
const FUNCTIONS: &[(&str, Function)] = &[
    ("ancestor", Function::Ancestor),
    ("ancestorname", Function::AncestorName),
    ("attr", Function::Attributes),
    ("attrib", Function::Attributes),
    ("attributes", Function::Attributes),
    ("child", Function::Child(Kinds::All)),
    ("childcount", Function::ChildCount(Kinds::All)),
    ("childfile", Function::Child(Kinds::Files)),
    ("childfilecount", Function::ChildCount(Kinds::Files)),
    ("childfolder", Function::Child(Kinds::Folders)),
    ("childfoldercount", Function::ChildCount(Kinds::Folders)),
    ("da", Function::DateAccessed),
    (
        "dadate",
        Function::DatePart(DateColumn::Accessed, DatePart::Date),
    ),
    (
        "daday",
        Function::DatePart(DateColumn::Accessed, DatePart::Day),
    ),
    (
        "dadayofweek",
        Function::DatePart(DateColumn::Accessed, DatePart::DayOfWeek),
    ),
    (
        "dadow",
        Function::DatePart(DateColumn::Accessed, DatePart::DayOfWeek),
    ),
    (
        "dahour",
        Function::DatePart(DateColumn::Accessed, DatePart::Hour),
    ),
    (
        "damonth",
        Function::DatePart(DateColumn::Accessed, DatePart::Month),
    ),
    ("dateaccessed", Function::DateAccessed),
    (
        "dateaccesseddate",
        Function::DatePart(DateColumn::Accessed, DatePart::Date),
    ),
    (
        "dateaccessedday",
        Function::DatePart(DateColumn::Accessed, DatePart::Day),
    ),
    (
        "dateaccesseddayofweek",
        Function::DatePart(DateColumn::Accessed, DatePart::DayOfWeek),
    ),
    (
        "dateaccesseddow",
        Function::DatePart(DateColumn::Accessed, DatePart::DayOfWeek),
    ),
    (
        "dateaccessedhour",
        Function::DatePart(DateColumn::Accessed, DatePart::Hour),
    ),
    (
        "dateaccessedmonth",
        Function::DatePart(DateColumn::Accessed, DatePart::Month),
    ),
    (
        "dateaccessedtime",
        Function::DatePart(DateColumn::Accessed, DatePart::Time),
    ),
    (
        "dateaccessedyear",
        Function::DatePart(DateColumn::Accessed, DatePart::Year),
    ),
    ("datecreated", Function::DateCreated),
    (
        "datecreateddate",
        Function::DatePart(DateColumn::Created, DatePart::Date),
    ),
    (
        "datecreatedday",
        Function::DatePart(DateColumn::Created, DatePart::Day),
    ),
    (
        "datecreateddayofweek",
        Function::DatePart(DateColumn::Created, DatePart::DayOfWeek),
    ),
    (
        "datecreateddow",
        Function::DatePart(DateColumn::Created, DatePart::DayOfWeek),
    ),
    (
        "datecreatedhour",
        Function::DatePart(DateColumn::Created, DatePart::Hour),
    ),
    (
        "datecreatedmonth",
        Function::DatePart(DateColumn::Created, DatePart::Month),
    ),
    (
        "datecreatedtime",
        Function::DatePart(DateColumn::Created, DatePart::Time),
    ),
    (
        "datecreatedyear",
        Function::DatePart(DateColumn::Created, DatePart::Year),
    ),
    ("datemodified", Function::DateModified),
    (
        "datemodifieddate",
        Function::DatePart(DateColumn::Modified, DatePart::Date),
    ),
    (
        "datemodifiedday",
        Function::DatePart(DateColumn::Modified, DatePart::Day),
    ),
    (
        "datemodifieddayofweek",
        Function::DatePart(DateColumn::Modified, DatePart::DayOfWeek),
    ),
    (
        "datemodifieddow",
        Function::DatePart(DateColumn::Modified, DatePart::DayOfWeek),
    ),
    (
        "datemodifiedhour",
        Function::DatePart(DateColumn::Modified, DatePart::Hour),
    ),
    (
        "datemodifiedmonth",
        Function::DatePart(DateColumn::Modified, DatePart::Month),
    ),
    (
        "datemodifiedtime",
        Function::DatePart(DateColumn::Modified, DatePart::Time),
    ),
    (
        "datemodifiedyear",
        Function::DatePart(DateColumn::Modified, DatePart::Year),
    ),
    (
        "datime",
        Function::DatePart(DateColumn::Accessed, DatePart::Time),
    ),
    (
        "dayear",
        Function::DatePart(DateColumn::Accessed, DatePart::Year),
    ),
    ("dc", Function::DateCreated),
    (
        "dcdate",
        Function::DatePart(DateColumn::Created, DatePart::Date),
    ),
    (
        "dcday",
        Function::DatePart(DateColumn::Created, DatePart::Day),
    ),
    (
        "dcdayofweek",
        Function::DatePart(DateColumn::Created, DatePart::DayOfWeek),
    ),
    (
        "dcdow",
        Function::DatePart(DateColumn::Created, DatePart::DayOfWeek),
    ),
    (
        "dchour",
        Function::DatePart(DateColumn::Created, DatePart::Hour),
    ),
    (
        "dcmonth",
        Function::DatePart(DateColumn::Created, DatePart::Month),
    ),
    (
        "dctime",
        Function::DatePart(DateColumn::Created, DatePart::Time),
    ),
    (
        "dcyear",
        Function::DatePart(DateColumn::Created, DatePart::Year),
    ),
    ("depth", Function::Depth),
    ("descendant", Function::Descendant(Kinds::All)),
    ("descendantcount", Function::DescendantCount(Kinds::All)),
    ("descendantfile", Function::Descendant(Kinds::Files)),
    (
        "descendantfilecount",
        Function::DescendantCount(Kinds::Files),
    ),
    ("descendantfolder", Function::Descendant(Kinds::Folders)),
    (
        "descendantfoldercount",
        Function::DescendantCount(Kinds::Folders),
    ),
    ("dm", Function::DateModified),
    (
        "dmdate",
        Function::DatePart(DateColumn::Modified, DatePart::Date),
    ),
    (
        "dmday",
        Function::DatePart(DateColumn::Modified, DatePart::Day),
    ),
    (
        "dmdayofweek",
        Function::DatePart(DateColumn::Modified, DatePart::DayOfWeek),
    ),
    (
        "dmdow",
        Function::DatePart(DateColumn::Modified, DatePart::DayOfWeek),
    ),
    (
        "dmhour",
        Function::DatePart(DateColumn::Modified, DatePart::Hour),
    ),
    (
        "dmmonth",
        Function::DatePart(DateColumn::Modified, DatePart::Month),
    ),
    (
        "dmtime",
        Function::DatePart(DateColumn::Modified, DatePart::Time),
    ),
    (
        "dmyear",
        Function::DatePart(DateColumn::Modified, DatePart::Year),
    ),
    ("empty", Function::Empty),
    ("ext", Function::Ext),
    ("extension", Function::Extension),
    ("fileid", Function::FileId),
    ("frn", Function::FileId),
    ("fullpath", Function::FullPath),
    ("fullpathlen", Function::PathLength),
    ("fullpathlength", Function::PathLength),
    ("len", Function::NameLength),
    ("loc", Function::Location),
    ("location", Function::Location),
    ("name", Function::Name),
    ("namelen", Function::NameLength),
    ("namelength", Function::NameLength),
    ("parent", Function::Parent),
    ("parentcount", Function::Depth),
    ("parentfileid", Function::ParentFileId),
    ("parentfrn", Function::ParentFileId),
    ("parentname", Function::ParentName),
    ("parents", Function::Depth),
    ("root", Function::Root),
    ("sibling", Function::Sibling(Kinds::All)),
    ("siblingfile", Function::Sibling(Kinds::Files)),
    ("siblingfolder", Function::Sibling(Kinds::Folders)),
    ("size", Function::Size),
    ("stem", Function::Stem),
];

/// Looks up a function name as written (before the `:`). Unknown names give
/// `None`, and the text stays literal.
pub fn lookup_function(name: &str) -> Option<Function> {
    let n = normalize_name(name);
    FUNCTIONS
        .binary_search_by(|(k, _)| (*k).cmp(n.as_str()))
        .ok()
        .map(|i| FUNCTIONS[i].1)
}

/// Lower-cases ASCII letters and drops dashes: modifier and function names are
/// case-insensitive and their dashes are optional (SYN-015).
pub fn normalize_name(name: &str) -> String {
    name.chars()
        .filter(|&c| c != '-')
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// Looks up a modifier name as written (before the `:`). `no` in front
/// disables it (`no-case:`, 1.4 `nocase:`, SYN-019); `no-!:` disables the `!`
/// operator. Unknown names give `None`: the caller then reads the text as
/// literal, like Everything does for names it does not know.
pub fn lookup_modifier(name: &str) -> Option<Modifier> {
    let n = normalize_name(name);
    if n == "no!" {
        return Some(Modifier {
            kind: ModifierKind::ExclOperator,
            on: false,
        });
    }
    let find = |s: &str| {
        MODIFIERS
            .binary_search_by(|(k, _)| (*k).cmp(s))
            .ok()
            .map(|i| MODIFIERS[i].1)
    };
    if let Some(kind) = find(&n) {
        return Some(Modifier { kind, on: true });
    }
    let rest = n.strip_prefix("no")?;
    find(rest).map(|kind| Modifier { kind, on: false })
}

/// White space that separates terms. Only ASCII white space: other Unicode
/// spaces (U+3000 ...) are ordinary name characters.
pub fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\r' | '\n')
}

/// A read position in the search text.
#[derive(Clone, Debug)]
pub struct Cursor {
    chars: Vec<char>,
    pos: usize,
}

impl Cursor {
    /// A cursor at the start of `text`.
    pub fn new(text: &str) -> Self {
        Self {
            chars: text.chars().collect(),
            pos: 0,
        }
    }

    /// The current position, in characters.
    pub fn pos(&self) -> usize {
        self.pos
    }

    /// Moves to a position saved with [`Cursor::pos`].
    pub fn set_pos(&mut self, pos: usize) {
        self.pos = pos.min(self.chars.len());
    }

    /// True at the end of the text.
    pub fn at_end(&self) -> bool {
        self.pos >= self.chars.len()
    }

    /// The character at the cursor.
    pub fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    /// The character `n` places after the cursor.
    pub fn peek_at(&self, n: usize) -> Option<char> {
        self.chars.get(self.pos + n).copied()
    }

    /// Consumes and returns one character.
    pub fn bump(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.pos += 1;
        Some(c)
    }

    /// Consumes `c` if it is next.
    pub fn eat(&mut self, c: char) -> bool {
        if self.peek() == Some(c) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    /// Skips white space.
    pub fn skip_space(&mut self) {
        while self.peek().is_some_and(is_space) {
            self.pos += 1;
        }
    }

    /// Consumes the rest of the text, verbatim.
    pub fn take_rest(&mut self) -> String {
        let s: String = self.chars[self.pos..].iter().collect();
        self.pos = self.chars.len();
        s
    }

    /// True if the next characters are the word `w`, followed by white space,
    /// the end, `|`, `<` or `>` (a stand-alone `AND`, `OR` or `NOT`).
    pub fn at_word(&self, w: &str) -> bool {
        let mut n = 0;
        for c in w.chars() {
            if self.peek_at(n) != Some(c) {
                return false;
            }
            n += 1;
        }
        self.peek_at(n)
            .is_none_or(|c| is_space(c) || matches!(c, '|' | '<' | '>'))
    }
}

/// A `modifier:` prefix found at the cursor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Prefix {
    /// The modifier.
    pub modifier: Modifier,
    /// Written with `?` in front: applies to the whole query (SYN-018).
    pub global: bool,
    /// Written with `*` before the colon: the rest of the query is literal
    /// (SYN-016).
    pub star: bool,
    /// Characters the prefix takes, colon included.
    pub len: usize,
}

/// Reads a `[?]name[*]:` prefix at the cursor without consuming it. Returns
/// `None` unless `name` is a known modifier.
pub fn scan_prefix(cur: &Cursor) -> Option<Prefix> {
    let mut n = 0;
    let global = cur.peek() == Some('?');
    if global {
        n += 1;
    }
    let start = n;
    let mut name = String::new();
    while let Some(c) = cur.peek_at(n) {
        if c == ':' || c == '"' || c == '|' || c == '<' || c == '>' || is_space(c) {
            break;
        }
        name.push(c);
        n += 1;
        if n - start > 64 {
            return None;
        }
    }
    if cur.peek_at(n) != Some(':') {
        return None;
    }
    let star = name.ends_with('*');
    if star {
        name.pop();
    }
    let modifier = lookup_modifier(&name)?;
    Some(Prefix {
        modifier,
        global,
        star,
        len: n + 1,
    })
}

/// Reads a `function:` prefix at the cursor without consuming it: the
/// function and the characters the prefix takes, colon included.
pub fn scan_function(cur: &Cursor) -> Option<(Function, usize)> {
    let mut name = String::new();
    let mut n = 0;
    while let Some(c) = cur.peek_at(n) {
        if c == ':' {
            return lookup_function(&name).map(|f| (f, n + 1));
        }
        if c == '"' || c == '|' || c == '<' || c == '>' || c == '?' || c == '*' || is_space(c) {
            return None;
        }
        name.push(c);
        n += 1;
        if n > 64 {
            return None;
        }
    }
    None
}

/// Reads a function's value at the cursor: leading comparison characters
/// (`<`, `>`, `=`, `!`) belong to it, so `size:<1mb` and `<size:>1mb>`
/// work; after them it reads like [`scan_text`] with `<` literal.
pub fn scan_value(cur: &mut Cursor, in_group: bool) -> TermText {
    let mut text = String::new();
    while let Some(c) = cur.peek().filter(|c| matches!(c, '<' | '>' | '=' | '!')) {
        text.push(c);
        cur.bump();
    }
    let rest = scan_text(
        cur,
        TextMode {
            regex: false,
            in_group,
            groups_allowed: false,
        },
    );
    text.push_str(&rest.text);
    TermText {
        text,
        quoted: rest.quoted,
    }
}

/// How [`scan_text`] reads a term.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextMode {
    /// A `regex:` term: `|` and `<` belong to the pattern; only white space
    /// (and `>` inside a group) ends it.
    pub regex: bool,
    /// Inside `< >`: an unquoted `>` closes the group.
    pub in_group: bool,
    /// An unquoted `<` starts a group (false once nesting is too deep, so
    /// `<` is then literal).
    pub groups_allowed: bool,
}

/// Term text read by [`scan_text`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TermText {
    /// The text with quote characters removed.
    pub text: String,
    /// The term contained a `"`.
    pub quoted: bool,
}

/// Reads term text at the cursor: up to unquoted white space, `|`, `<`, a
/// group-closing `>`, or the end (SYN-006). `"` toggles quoting and is
/// dropped; an unterminated quote runs to the end of the text.
pub fn scan_text(cur: &mut Cursor, mode: TextMode) -> TermText {
    let mut text = String::new();
    let mut quoted = false;
    let mut in_quote = false;
    while let Some(c) = cur.peek() {
        if c == '"' {
            in_quote = !in_quote;
            quoted = true;
            cur.bump();
            continue;
        }
        if !in_quote {
            let stop = is_space(c)
                || (c == '>' && mode.in_group)
                || (!mode.regex && c == '|')
                || (!mode.regex && c == '<' && mode.groups_allowed);
            if stop {
                break;
            }
        }
        text.push(c);
        cur.bump();
    }
    TermText { text, quoted }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(kind: ModifierKind, on: bool) -> Option<Modifier> {
        Some(Modifier { kind, on })
    }

    #[test]
    fn modifier_table_is_sorted() {
        assert!(MODIFIERS.windows(2).all(|w| w[0].0 < w[1].0));
        assert!(FUNCTIONS.windows(2).all(|w| w[0].0 < w[1].0));
    }

    #[test]
    fn functions_and_values() {
        assert_eq!(
            lookup_function("Date-Modified"),
            Some(Function::DateModified)
        );
        assert_eq!(lookup_function("DM"), Some(Function::DateModified));
        assert_eq!(lookup_function("attr"), Some(Function::Attributes));
        assert_eq!(lookup_function("case"), None);
        assert_eq!(
            scan_function(&Cursor::new("size:>1mb")),
            Some((Function::Size, 5))
        );
        assert_eq!(scan_function(&Cursor::new("?size:1")), None);
        assert_eq!(scan_function(&Cursor::new("sizes:1")), None);
        assert_eq!(scan_function(&Cursor::new("size")), None);
        let mut c = Cursor::new("<1mb foo");
        assert_eq!(scan_value(&mut c, false).text, "<1mb");
        let mut c = Cursor::new(">=1kb> x");
        assert_eq!(scan_value(&mut c, true).text, ">=1kb");
        assert_eq!(c.peek(), Some('>'));
        let mut c = Cursor::new("\"2024-01-01 10:00\"|x");
        let v = scan_value(&mut c, false);
        assert_eq!((v.text.as_str(), v.quoted), ("2024-01-01 10:00", true));
        assert_eq!(c.peek(), Some('|'));
        let mut c = Cursor::new("a<b");
        assert_eq!(scan_value(&mut c, false).text, "a<b");
    }

    #[test]
    fn names_ignore_case_and_dashes() {
        // SYN-015, SYN-019
        assert_eq!(lookup_modifier("case"), m(ModifierKind::Case, true));
        assert_eq!(lookup_modifier("CASE"), m(ModifierKind::Case, true));
        assert_eq!(lookup_modifier("no-case"), m(ModifierKind::Case, false));
        assert_eq!(lookup_modifier("nocase"), m(ModifierKind::Case, false));
        assert_eq!(
            lookup_modifier("whole-words"),
            m(ModifierKind::WholeWords, true)
        );
        assert_eq!(lookup_modifier("noww"), m(ModifierKind::WholeWords, false));
        assert_eq!(
            lookup_modifier("no-whole-filename"),
            m(ModifierKind::Whole, false)
        );
        assert_eq!(lookup_modifier("\\"), m(ModifierKind::Path, true));
        assert_eq!(lookup_modifier("^"), m(ModifierKind::StartWith, true));
        assert_eq!(lookup_modifier("$"), m(ModifierKind::EndWith, true));
        assert_eq!(
            lookup_modifier("start-with"),
            m(ModifierKind::StartWith, true)
        );
        assert_eq!(lookup_modifier("nopath"), m(ModifierKind::Path, false));
        assert_eq!(
            lookup_modifier("no-!"),
            m(ModifierKind::ExclOperator, false)
        );
        assert_eq!(lookup_modifier("nofileonly"), m(ModifierKind::File, false));
        assert_eq!(lookup_modifier("size"), None);
        assert_eq!(lookup_modifier("notes"), None);
        assert_eq!(lookup_modifier(""), None);
        assert_eq!(lookup_modifier("c"), None);
    }

    #[test]
    fn prefixes() {
        let p = scan_prefix(&Cursor::new("case:foo")).unwrap();
        assert_eq!(
            (p.modifier.kind, p.global, p.star, p.len),
            (ModifierKind::Case, false, false, 5)
        );
        let p = scan_prefix(&Cursor::new("?ww:x")).unwrap();
        assert!(p.global && p.len == 4);
        let p = scan_prefix(&Cursor::new("regex*:a b")).unwrap();
        assert!(p.star && p.len == 7);
        assert_eq!(scan_prefix(&Cursor::new("c:\\windows")), None);
        assert_eq!(scan_prefix(&Cursor::new("case")), None);
        assert_eq!(scan_prefix(&Cursor::new("\"case\":x")), None);
    }

    #[test]
    fn text_with_quotes() {
        let mode = TextMode {
            regex: false,
            in_group: false,
            groups_allowed: true,
        };
        let mut c = Cursor::new("foo\" bar|<\"baz qux");
        let t = scan_text(&mut c, mode);
        assert_eq!(t.text, "foo bar|<baz");
        assert!(t.quoted);
        assert_eq!(c.peek(), Some(' '));
        let mut c = Cursor::new("a|b");
        assert_eq!(scan_text(&mut c, mode).text, "a");
        let mut c = Cursor::new("a|b<c> d");
        let regex = TextMode {
            regex: true,
            in_group: true,
            ..mode
        };
        assert_eq!(scan_text(&mut c, regex).text, "a|b<c");
        let mut c = Cursor::new("\"unterminated rest");
        assert_eq!(scan_text(&mut c, mode).text, "unterminated rest");
    }

    #[test]
    fn literal_words() {
        assert!(Cursor::new("AND b").at_word("AND"));
        assert!(Cursor::new("OR").at_word("OR"));
        assert!(!Cursor::new("ORANGE").at_word("OR"));
        assert!(!Cursor::new("and").at_word("AND"));
    }
}
