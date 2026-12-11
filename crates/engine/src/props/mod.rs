//! The property catalog (M3.1e, PARITY 1.10, D-046).
//!
//! Everything 1.5 knows 418 properties (`Everything3.h`) under 572 names
//! (`property_name_to_id_macro.h`). `catalog.rs` is generated from those two
//! headers ([`generate`]), so every property has an id, a value type and its
//! names here, and:
//!
//! - **a function**: every name is a search function (`width:>1000`,
//!   `title:report`). Names of properties Glass Finder computes resolve to the
//!   engine's functions ([`function`]); the others have no values yet
//!   (gathering comes with M3.7), so their terms match `unknown` only;
//! - **a column and a sort key**: [`Column`] reads one property for any
//!   entry and sorts ids by it (unknown last, then by name).
//!
//! `$name:` substitution ([`Template`]) also lives here: it reads text
//! properties of an entry.

pub mod generate;

#[rustfmt::skip]
mod catalog;

pub use catalog::ids;

use crate::index::store::{EntryId, Store};
use crate::query::lex::{Function, Kinds};
use crate::query::parse::NumberProperty;
use crate::query::text::LITERAL_MARK;
use crate::query::value::UNKNOWN;
use crate::query::{CancelToken, Cancelled};
use std::cmp::Ordering;

/// A property id (`Everything3.h`, 0 to 417).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PropertyId(pub u16);

/// The value type `Everything3.h` gives a property.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[allow(missing_docs, reason = "the header's names")]
pub enum ValueType {
    Null,
    Byte,
    Word,
    Dword,
    DwordFixedQ1k,
    Uint64,
    Uint128,
    Oword,
    Dimensions,
    Pstring,
    PstringMultistring,
    PstringStringReference,
    SizeT,
    Int32FixedQ1k,
    Int32FixedQ1m,
    PstringFolderReference,
    PstringFileOrFolderReference,
    Blob8,
    DwordGetText,
    WordGetText,
    Blob16,
    ByteGetText,
    Propvariant,
}

/// How a property's values are written and compared in a search (D-046).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PropertyKind {
    /// Text, matched like a term.
    Text,
    /// An integer.
    Number,
    /// Bytes, with size units (`size-on-disk:>1mb`).
    Size,
    /// A FILETIME, with the date syntax.
    Date,
    /// 100 ns ticks, with the duration syntax (`length:>3m`).
    Duration,
    /// A decimal stored times the scale (`aspect-ratio:1.5` = 1500).
    Fixed(u32),
    /// A hash or another binary value, written in hex.
    Bytes,
    /// `width x height`.
    Dimensions,
    /// No value (the separator).
    None,
}

impl PropertyKind {
    /// Values compare as numbers.
    pub fn is_numeric(self) -> bool {
        matches!(
            self,
            Self::Number | Self::Size | Self::Date | Self::Duration | Self::Fixed(_)
        )
    }
}

/// One property.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Info {
    /// The id.
    pub id: PropertyId,
    /// The header's constant (`DATE_MODIFIED`).
    pub ident: &'static str,
    /// The display name (`date-modified`).
    pub name: &'static str,
    /// The header's value type.
    pub value_type: ValueType,
    /// How values are read.
    pub kind: PropertyKind,
}

/// Every property, by id.
pub fn all() -> &'static [Info] {
    &catalog::PROPERTIES
}

/// The property with this id.
///
/// # Panics
///
/// When `id` is not in the catalog (ids come from it).
pub fn info(id: PropertyId) -> &'static Info {
    &catalog::PROPERTIES[usize::from(id.0)]
}

/// Every accepted name with its id, in key order (lower case, no `-`).
pub fn names() -> impl Iterator<Item = (&'static str, PropertyId)> {
    catalog::NAMES.iter().map(|&(_, name, id)| (name, id))
}

/// The property a name stands for: ASCII case and `-` are ignored
/// (`Date-Modified`, `datemodified`).
pub fn lookup(name: &str) -> Option<PropertyId> {
    let key = generate::key(name);
    catalog::NAMES
        .binary_search_by(|(k, _, _)| (*k).cmp(key.as_str()))
        .ok()
        .map(|i| catalog::NAMES[i].2)
}

/// Where Glass Finder gets a property's values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// A number column or a value derived from the tree.
    Number(NumberProperty),
    /// The attributes column.
    Attributes,
    /// Text from the name or the tree.
    Text(TextSource),
    /// Not indexed and not gathered yet: always unknown.
    NotIndexed,
}

/// Text properties Glass Finder computes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextSource {
    /// The name.
    Name,
    /// Files: the name before the last `.`; folders: the name.
    Stem,
    /// The text after the last `.` (folders have none).
    Extension,
    /// The full path.
    FullPath,
    /// The parent's full path.
    ParentPath,
    /// The parent's name.
    ParentName,
    /// The type as Explorer names it without a registered description:
    /// `File folder`, `TXT File`, `File` (M3.4; the registered names are
    /// not read yet). Shown and sorted; `type:` searches stay unknown.
    Type,
}

/// Where a property's values come from.
pub fn source(id: PropertyId) -> Source {
    use NumberProperty as N;
    use ids as i;
    let n = Source::Number;
    match id {
        // Everything finds nothing for `long-name:` in a file list (M3.2c).
        i::NAME => Source::Text(TextSource::Name),
        i::STEM => Source::Text(TextSource::Stem),
        i::EXTENSION => Source::Text(TextSource::Extension),
        i::FULL_PATH | i::LONG_FULL_PATH => Source::Text(TextSource::FullPath),
        i::PATH | i::PARENT_PATH => Source::Text(TextSource::ParentPath),
        i::PARENT_NAME => Source::Text(TextSource::ParentName),
        i::TYPE => Source::Text(TextSource::Type),
        i::SIZE => n(N::Size),
        i::DATE_MODIFIED => n(N::DateModified),
        i::DATE_CREATED => n(N::DateCreated),
        i::DATE_ACCESSED => n(N::DateAccessed),
        i::ATTRIBUTES => Source::Attributes,
        i::NAME_LENGTH => n(N::NameLength),
        i::FULL_PATH_LENGTH => n(N::PathLength),
        i::NAME_LENGTH_IN_UTF8_BYTES => n(N::NameBytes),
        i::FULL_PATH_LENGTH_IN_UTF8_BYTES => n(N::PathBytes),
        i::FOLDER_DEPTH => n(N::Depth),
        i::CHILD_COUNT => n(N::ChildCount(Kinds::All)),
        i::CHILD_FILE_COUNT => n(N::ChildCount(Kinds::Files)),
        i::CHILD_FOLDER_COUNT => n(N::ChildCount(Kinds::Folders)),
        i::DESCENDANT_COUNT => n(N::DescendantCount(Kinds::All)),
        i::DESCENDANT_FILE_COUNT => n(N::DescendantCount(Kinds::Files)),
        i::DESCENDANT_FOLDER_COUNT => n(N::DescendantCount(Kinds::Folders)),
        i::SIBLING_COUNT => n(N::SiblingCount(Kinds::All)),
        i::SIBLING_FILE_COUNT => n(N::SiblingCount(Kinds::Files)),
        i::SIBLING_FOLDER_COUNT => n(N::SiblingCount(Kinds::Folders)),
        i::FILE_ID => n(N::FileId),
        i::PARENT_FILE_ID => n(N::ParentFileId),
        _ => Source::NotIndexed,
    }
}

/// The search function a property name stands for: the engine's own
/// function where it has one (so `stem:` and `parent-path:` read like
/// Everything's text properties), else [`Function::Property`].
pub fn function(id: PropertyId) -> Function {
    match source(id) {
        Source::Text(t) => match t {
            TextSource::Name => Function::Name,
            TextSource::Stem => Function::Stem,
            TextSource::Extension => Function::Extension,
            TextSource::FullPath => Function::FullPath,
            TextSource::ParentPath if id == ids::PARENT_PATH => Function::ParentPath,
            TextSource::ParentPath => Function::Location,
            TextSource::ParentName => Function::ParentName,
            TextSource::Type => Function::Property(id),
        },
        Source::Attributes => Function::Attributes,
        Source::Number(p) => match p {
            NumberProperty::Size => Function::Size,
            NumberProperty::DateModified => Function::DateModified,
            NumberProperty::DateCreated => Function::DateCreated,
            NumberProperty::DateAccessed => Function::DateAccessed,
            NumberProperty::NameLength => Function::NameLength,
            NumberProperty::PathLength => Function::PathLength,
            NumberProperty::NameBytes => Function::NameBytes,
            NumberProperty::PathBytes => Function::PathBytes,
            NumberProperty::Depth => Function::Depth,
            NumberProperty::ChildCount(k) => Function::ChildCount(k),
            NumberProperty::DescendantCount(k) => Function::DescendantCount(k),
            NumberProperty::SiblingCount(k) => Function::SiblingCount(k),
            NumberProperty::FileId => Function::FileId,
            NumberProperty::ParentFileId => Function::ParentFileId,
        },
        Source::NotIndexed => Function::Property(id),
    }
}

/// A text property of one entry; `None` when it has none (a root's parent).
pub fn text(store: &Store, entry: EntryId, source: TextSource) -> Option<String> {
    let mut name = store.name(entry).to_string();
    let folder = store.is_folder(entry);
    match source {
        TextSource::Name => Some(name),
        TextSource::Stem => {
            if let Some(i) = name.rfind('.').filter(|_| !folder) {
                name.truncate(i);
            }
            Some(name)
        }
        TextSource::Extension => Some(match name.rfind('.') {
            Some(i) if !folder => name[i + 1..].to_owned(),
            _ => String::new(),
        }),
        TextSource::FullPath => Some(store.full_path(entry)),
        TextSource::ParentPath => store.parent(entry).map(|p| store.full_path(p)),
        TextSource::ParentName => store.parent(entry).map(|p| store.name(p).to_string()),
        TextSource::Type => Some(if folder {
            "File folder".to_owned()
        } else {
            match name.rfind('.') {
                Some(i) if i + 1 < name.len() => format!("{} File", name[i + 1..].to_uppercase()),
                _ => "File".to_owned(),
            }
        }),
    }
}

// ----- columns ---------------------------------------------------------------

/// One property's value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    /// Not known (not indexed, not gathered, or none for this entry).
    Unknown,
    /// A number (see [`PropertyKind`] for its unit).
    Number(u64),
    /// Text.
    Text(String),
}

/// A property as a column: its value for any entry, and a sort key. Counts
/// are computed for the whole store when the column is made (a few
/// milliseconds at 2M entries); other values are read per entry.
#[derive(Clone, Debug)]
pub struct Column {
    id: PropertyId,
    source: Source,
    /// Per-entry values of a property that needs a pass over the store.
    pass: Option<Vec<u64>>,
}

impl Column {
    /// The column for `id` over `store`'s current content.
    ///
    /// # Errors
    ///
    /// [`Cancelled`] when `cancel` fires during a pass.
    pub fn new(store: &Store, id: PropertyId, cancel: &CancelToken) -> Result<Self, Cancelled> {
        let source = source(id);
        let pass = match source {
            Source::Number(p) if p.needs_pass() => {
                Some(crate::query::derived_values(store, p, cancel)?)
            }
            _ => None,
        };
        Ok(Self { id, source, pass })
    }

    /// The property.
    pub fn id(&self) -> PropertyId {
        self.id
    }

    /// The value for a live entry.
    pub fn value(&self, store: &Store, entry: EntryId) -> Value {
        let number = |v: Option<u64>| v.map_or(Value::Unknown, Value::Number);
        match self.source {
            Source::NotIndexed => Value::Unknown,
            Source::Attributes => number(store.attributes(entry).map(u64::from)),
            Source::Text(t) => text(store, entry, t).map_or(Value::Unknown, Value::Text),
            Source::Number(p) => match &self.pass {
                Some(v) => number(v.get(entry.index()).copied().filter(|&x| x != UNKNOWN)),
                None if p.is_derived() => number(
                    Some(crate::query::derived_value(store, entry, p)).filter(|&x| x != UNKNOWN),
                ),
                None => number(p.get(store, entry)),
            },
        }
    }

    /// Sorts live ids by this column: unknown values last, text ignoring
    /// case ([`crate::results::cmp_names`]), equal values by name, then id.
    /// `descending` reverses the values; unknown stays last.
    pub fn sort(&self, store: &Store, ids: &mut [u32], descending: bool) {
        let mut keyed: Vec<(Value, u32)> = ids
            .iter()
            .map(|&i| (self.value(store, EntryId::new(i)), i))
            .collect();
        let by_name = |a: u32, b: u32| {
            crate::results::cmp_names(
                store.name(EntryId::new(a)).as_bytes(),
                store.name(EntryId::new(b)).as_bytes(),
            )
            .then(a.cmp(&b))
        };
        keyed.sort_by(|(va, a), (vb, b)| {
            let values = match (va, vb) {
                (Value::Unknown, Value::Unknown) => Ordering::Equal,
                (Value::Unknown, _) => return Ordering::Greater,
                (_, Value::Unknown) => return Ordering::Less,
                (Value::Number(x), Value::Number(y)) => x.cmp(y),
                (Value::Text(x), Value::Text(y)) => {
                    crate::results::cmp_names(x.as_bytes(), y.as_bytes())
                }
                (Value::Number(_), Value::Text(_)) => Ordering::Less,
                (Value::Text(_), Value::Number(_)) => Ordering::Greater,
            };
            let values = if descending { values.reverse() } else { values };
            values.then_with(|| by_name(*a, *b))
        });
        for (slot, (_, i)) in ids.iter_mut().zip(keyed) {
            *slot = i;
        }
    }
}

// ----- substitution ----------------------------------------------------------

/// A value with `$property:` references (FN-040, FN-091): `$stem:.jpg`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Template {
    pieces: Vec<Piece>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Piece {
    Text(String),
    Property(PropertyId),
}

impl Template {
    /// Reads `$name:` references to catalog properties; `None` when there
    /// are none. `$0:` to `$9:` (regex captures, RX-008) and unknown names
    /// stay text.
    pub fn parse(text: &str) -> Option<Self> {
        let mut pieces = Vec::new();
        let mut lit = String::new();
        let mut rest = text;
        let mut any = false;
        while let Some(i) = rest.find('$') {
            lit.push_str(&rest[..i]);
            let after = &rest[i + 1..];
            let name_len = after
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
                .unwrap_or(after.len());
            let name = &after[..name_len];
            let id = (name.len() > 1 && after[name_len..].starts_with(':'))
                .then(|| lookup(name))
                .flatten();
            match id {
                Some(id) => {
                    if !lit.is_empty() {
                        pieces.push(Piece::Text(std::mem::take(&mut lit)));
                    }
                    pieces.push(Piece::Property(id));
                    any = true;
                    rest = &after[name_len + 1..];
                }
                None => {
                    lit.push('$');
                    rest = after;
                }
            }
        }
        lit.push_str(rest);
        if !lit.is_empty() {
            pieces.push(Piece::Text(lit));
        }
        any.then_some(Self { pieces })
    }

    /// The text without the references (it decides the term's settings).
    pub fn literal_text(&self) -> String {
        self.pieces
            .iter()
            .filter_map(|p| match p {
                Piece::Text(t) => Some(t.as_str()),
                Piece::Property(_) => None,
            })
            .collect()
    }

    /// The literal text before the first reference and after the last one
    /// (empty when the template starts or ends with a reference): every
    /// expansion starts and ends with them.
    pub fn literal_ends(&self) -> (&str, &str) {
        fn text(p: Option<&Piece>) -> &str {
            match p {
                Some(Piece::Text(t)) => t.as_str(),
                _ => "",
            }
        }
        (text(self.pieces.first()), text(self.pieces.last()))
    }

    /// The text for `entry`: each reference replaced by the entry's value,
    /// written as literal text ([`LITERAL_MARK`] before `*`, `?`, `#`, `[`,
    /// `]`; with `regex`, escaped). A property without a value gives nothing.
    pub fn expand(&self, store: &Store, entry: EntryId, regex: bool) -> String {
        let mut out = String::new();
        for p in &self.pieces {
            match p {
                Piece::Text(t) => out.push_str(t),
                Piece::Property(id) => {
                    let v = match source(*id) {
                        Source::Text(t) => text(store, entry, t),
                        Source::Number(n) if !n.needs_pass() => {
                            let v = if n.is_derived() {
                                Some(crate::query::derived_value(store, entry, n))
                                    .filter(|&x| x != UNKNOWN)
                            } else {
                                n.get(store, entry)
                            };
                            v.map(|x| x.to_string())
                        }
                        _ => None,
                    };
                    let Some(v) = v else { continue };
                    if regex {
                        out.push_str(&regex::escape(&v));
                    } else {
                        for c in v.chars() {
                            if matches!(c, '*' | '?' | '#' | '[' | ']') {
                                out.push(LITERAL_MARK);
                            }
                            out.push(c);
                        }
                    }
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests;
