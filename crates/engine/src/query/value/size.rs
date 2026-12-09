//! Size values (PARITY 1.7): bytes, units, named sizes.

use super::{MAX_KNOWN, Span};

const KB: u64 = 1024;
const MB: u64 = KB * 1024;

/// Named sizes from Everything's Search Syntax help (SIZE-005).
const NAMED: &[(&str, u64, u64)] = &[
    ("empty", 0, 0),
    ("tiny", 1, 10 * KB),
    ("small", 10 * KB + 1, 100 * KB),
    ("medium", 100 * KB + 1, MB),
    ("large", MB + 1, 16 * MB),
    ("huge", 16 * MB + 1, 128 * MB),
    ("gigantic", 128 * MB + 1, MAX_KNOWN),
];

/// Units, 1024-based (SIZE-002, SIZE-008): the power of 1024.
const UNITS: &[(&str, u32)] = &[
    ("", 0),
    ("b", 0),
    ("byte", 0),
    ("bytes", 0),
    ("k", 1),
    ("kb", 1),
    ("kib", 1),
    ("m", 2),
    ("mb", 2),
    ("mib", 2),
    ("g", 3),
    ("gb", 3),
    ("gib", 3),
    ("t", 4),
    ("tb", 4),
    ("tib", 4),
    ("p", 5),
    ("pb", 5),
    ("pib", 5),
    ("e", 6),
    ("eb", 6),
    ("eib", 6),
];

/// Reads one size: `65536`, `1kb`, `1.5 MB`, `tiny` ... A number with a unit
/// covers one step of its last digit (`1kb` = 1024 to 2047, `1.5mb` = 1.5 to
/// 1.6 MB minus one byte); plain bytes are exact. Decimals need a unit.
#[cfg(test)]
pub(crate) fn parse_size(text: &str) -> Option<Span> {
    parse_size_with(text, false)
}

/// [`parse_size`]; with `metric` (`metric:`, SIZE-003) `k`, `kb` ... `eb`
/// are powers of 1000. `kib` ... `eib` stay powers of 1024, and the named
/// sizes keep their thresholds (D-044).
pub(crate) fn parse_size_with(text: &str, metric: bool) -> Option<Span> {
    let lower = text.trim().to_ascii_lowercase();
    if let Some(&(_, lo, hi)) = NAMED.iter().find(|(n, ..)| *n == lower) {
        return Some(Span { lo, hi });
    }
    let digits_end = lower
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(lower.len());
    let (number, unit) = lower.split_at(digits_end);
    let unit = unit.trim();
    let &(_, power) = UNITS.iter().find(|(u, _)| *u == unit)?;
    let (int, frac) = number.split_once('.').unwrap_or((number, ""));
    if int.is_empty() || !int.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if !frac.bytes().all(|b| b.is_ascii_digit()) || (power == 0 && number.contains('.')) {
        return None;
    }
    let base: u128 = if metric && !unit.ends_with("ib") {
        1000
    } else {
        1024
    };
    let unit = base.pow(power);
    let scale = 10u128.checked_pow(u32::try_from(frac.len()).ok()?)?;
    let int: u128 = int.parse().ok()?;
    let frac: u128 = if frac.is_empty() {
        0
    } else {
        frac.parse().ok()?
    };
    let lo = int
        .checked_mul(unit)?
        .checked_add(frac.checked_mul(unit)? / scale)?;
    let step = (unit / scale).max(1);
    let clamp = |v: u128| u64::try_from(v).map_or(MAX_KNOWN, |v| v.min(MAX_KNOWN));
    Some(Span {
        lo: clamp(lo),
        hi: clamp(lo.saturating_add(step - 1)),
    })
}
