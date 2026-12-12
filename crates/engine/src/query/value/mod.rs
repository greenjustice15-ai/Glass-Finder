//! Values of search functions (PARITY 1.6 to 1.9): the comparison and range
//! syntax shared by every number property, and the scalar syntaxes of sizes,
//! dates and attributes.
//!
//! A scalar is read with its precision ([`Span`]): `1kb` is 1024 to 2047
//! bytes, `2024` is all of 2024. The comparison syntax then works on spans
//! (D-040, VERIFY against Everything). [`Bounds::Exact`] (sizes) compares
//! and ends ranges at the written value itself, so `size:>1kb` is more than
//! 1024 bytes; [`Bounds::Period`] (dates) uses the whole period, so
//! `dm:>2024` starts in 2025:
//!
//! | Written | Matches (Period) | Matches (Exact) |
//! |---|---|---|
//! | `v` | `lo ..= hi` (within the precision, CMP-001) | the same |
//! | `=v`, `==v` | exactly `lo` (CMP-002) | the same |
//! | `<v` | below `lo` | the same |
//! | `<=v` | up to `hi` | up to `lo` |
//! | `>v` | above `hi` | above `lo` |
//! | `>=v` | from `lo` | the same |
//! | `!=v` | every known value but `lo` (CMP-004) | the same |
//! | `!v` | every known value outside `lo ..= hi` (CMP-004) | the same |
//! | `a..b`, `a-b` | `lo(a) ..= hi(b)` (CMP-005) | `lo(a) ..= lo(b)` |
//! | `unknown` | values not indexed or not gathered (CMP-006) |
//! | nothing | any non-zero known value (CMP-007) |
//! | `x;y` | `x` or `y` (CMP-008) |
//!
//! A value that cannot be read makes the term match nothing (D-040).

mod attr;
mod date;
pub(crate) use date::civil_from_days;
mod duration;
mod ext;
mod parts;
mod size;

pub use attr::AttrTest;
pub(crate) use attr::parse_attributes;
pub(crate) use date::parse_date;
pub use date::{DateContext, DateOrder};
pub use duration::parse_duration;
pub use ext::{ExtTest, dotted_suffix, extension_of};
pub use parts::DatePart;
#[cfg(test)]
use parts::part_of;
pub(crate) use parts::{LocalOffsets, parse_part, wildcard_date};
#[cfg(test)]
use size::parse_size;
pub(crate) use size::parse_size_with;

/// The stored value of an unknown number (`UNKNOWN_U64` of the store).
pub const UNKNOWN: u64 = u64::MAX;
/// The largest known value.
pub(crate) const MAX_KNOWN: u64 = u64::MAX - 1;

/// How comparisons and range ends treat a scalar's precision (see the
/// module docs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Bounds {
    /// The written value itself (sizes).
    Exact,
    /// The whole period (dates).
    Period,
}

/// A scalar with its precision: every value in `lo ..= hi`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Span {
    pub lo: u64,
    pub hi: u64,
}

impl Span {
    /// A single exact value.
    pub(crate) fn exact(v: u64) -> Self {
        Self { lo: v, hi: v }
    }
}

/// The values a number function accepts: inclusive ranges of known values,
/// and whether unknown values match.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ValueSet {
    /// Sorted, disjoint and not adjacent; never contains [`UNKNOWN`].
    ranges: Vec<(u64, u64)>,
    unknown: bool,
}

impl ValueSet {
    /// Matches nothing.
    pub fn nothing() -> Self {
        Self::default()
    }

    /// True if `v` (a stored value; [`UNKNOWN`] for unknown) matches.
    pub fn contains(&self, v: u64) -> bool {
        if v == UNKNOWN {
            return self.unknown;
        }
        self.ranges.iter().any(|&(a, b)| a <= v && v <= b)
    }

    /// The ranges of known values that match, sorted and disjoint.
    pub fn ranges(&self) -> &[(u64, u64)] {
        &self.ranges
    }

    /// Unknown values match.
    pub fn matches_unknown(&self) -> bool {
        self.unknown
    }

    /// True if every value matching `self` also matches `other`.
    pub fn is_subset_of(&self, other: &Self) -> bool {
        (!self.unknown || other.unknown)
            && self
                .ranges
                .iter()
                .all(|&(a, b)| other.ranges.iter().any(|&(c, d)| c <= a && b <= d))
    }

    pub(crate) fn from_ranges(mut ranges: Vec<(u64, u64)>, unknown: bool) -> Self {
        ranges.retain(|&(a, b)| a <= b);
        ranges.sort_unstable();
        let mut merged: Vec<(u64, u64)> = Vec::with_capacity(ranges.len());
        for (a, b) in ranges {
            match merged.last_mut() {
                Some(last) if a <= last.1.saturating_add(1) => last.1 = last.1.max(b),
                _ => merged.push((a, b)),
            }
        }
        Self {
            ranges: merged,
            unknown,
        }
    }
}

/// Reads a plain count or id: decimal, or `0x` hex (FN-046). Exact.
pub(crate) fn parse_number(text: &str) -> Option<Span> {
    let t = text.trim();
    let v = match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(hex) => u64::from_str_radix(hex, 16).ok()?,
        None if !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit()) => t.parse().ok()?,
        None => return None,
    };
    Some(Span::exact(v.min(MAX_KNOWN)))
}

/// Every known value outside `lo ..= hi`.
fn outside(s: Span) -> Vec<(u64, u64)> {
    let mut v = Vec::new();
    if s.lo > 0 {
        v.push((0, s.lo - 1));
    }
    if s.hi < MAX_KNOWN {
        v.push((s.hi + 1, MAX_KNOWN));
    }
    v
}

/// Reads a function value (see the module docs). `scalar` reads one value;
/// `a-b` is a range when the whole text is not a scalar itself. `None`
/// when any item cannot be read.
pub(crate) fn parse_values(
    text: &str,
    scalar: impl Fn(&str) -> Option<Span>,
    bounds: Bounds,
) -> Option<ValueSet> {
    values(text, &scalar, bounds, false)
}

/// Like [`parse_values`], but an item that cannot be read is 0, as in
/// Everything: `size:abc` is `size:0`, `depth:abc` finds the roots and
/// `dm:>*-1` every date (measured in M3.2c, D-048). Sizes, counts and dates
/// read their values this way.
pub(crate) fn parse_numbers(
    text: &str,
    scalar: impl Fn(&str) -> Option<Span>,
    bounds: Bounds,
) -> Option<ValueSet> {
    values(text, &scalar, bounds, true)
}

fn values(
    text: &str,
    scalar: &impl Fn(&str) -> Option<Span>,
    bounds: Bounds,
    lenient: bool,
) -> Option<ValueSet> {
    let text = text.trim();
    if text.is_empty() {
        return Some(ValueSet::from_ranges(vec![(1, MAX_KNOWN)], false));
    }
    let mut ranges = Vec::new();
    let mut unknown = false;
    let mut any = false;
    for item in text.split(';') {
        let item = item.trim();
        if item.is_empty() {
            continue;
        }
        any = true;
        if item.eq_ignore_ascii_case("unknown") {
            unknown = true;
            continue;
        }
        ranges.extend(parse_item(item, scalar, bounds, lenient)?);
    }
    any.then(|| ValueSet::from_ranges(ranges, unknown))
}

const OPERATORS: &[&str] = &["==", "!=", "<=", ">=", "=", "<", ">", "!"];

fn parse_item(
    item: &str,
    scalar: &impl Fn(&str) -> Option<Span>,
    bounds: Bounds,
    lenient: bool,
) -> Option<Vec<(u64, u64)>> {
    let or_zero = |s: Option<Span>| s.or_else(|| lenient.then_some(Span::exact(0)));
    let op = OPERATORS.iter().find(|op| item.starts_with(**op)).copied();
    let rest = item[op.map_or(0, str::len)..].trim();
    let Some(op) = op else {
        let s = or_zero(range(rest, scalar, bounds))?;
        return Some(vec![(s.lo, s.hi)]);
    };
    let s = or_zero(scalar(rest))?;
    let s = match (bounds, op) {
        (Bounds::Exact, "<=" | ">") => Span::exact(s.lo),
        _ => s,
    };
    let r = match op {
        "=" | "==" => vec![(s.lo, s.lo)],
        "!=" => outside(Span::exact(s.lo)),
        "!" => outside(s),
        "<" if s.lo == 0 => Vec::new(),
        "<" => vec![(0, s.lo - 1)],
        "<=" => vec![(0, s.hi)],
        ">" => vec![(s.hi.saturating_add(1), MAX_KNOWN)],
        _ => vec![(s.lo, MAX_KNOWN)],
    };
    Some(r)
}

/// A scalar, `a..b` or `a-b`. Reversed ends are swapped.
fn range(text: &str, scalar: &impl Fn(&str) -> Option<Span>, bounds: Bounds) -> Option<Span> {
    let join = |a: Span, b: Span| {
        let (a, b) = if b.lo < a.lo { (b, a) } else { (a, b) };
        let hi = match bounds {
            Bounds::Exact => b.lo,
            Bounds::Period => b.hi,
        };
        Span { lo: a.lo, hi }
    };
    if let Some((a, b)) = text.split_once("..") {
        return Some(join(scalar(a.trim())?, scalar(b.trim())?));
    }
    if let Some(s) = scalar(text) {
        return Some(s);
    }
    text.match_indices('-').find_map(|(i, _)| {
        let (a, b) = (&text[..i], &text[i + 1..]);
        if a.is_empty() || b.is_empty() {
            return None;
        }
        Some(join(scalar(a.trim())?, scalar(b.trim())?))
    })
}

#[cfg(test)]
mod tests;
