//! Duration values (DATE-016 to DATE-019), in 100 ns ticks: for `length:`
//! and the other duration properties (M3.1e).
//!
//! Forms (D-044, VERIFY):
//!
//! - Units: `1h30m`, `90s`, `2min`, `1day` (`d`, `day`, `days`, `h`, `hour`,
//!   `hours`, `m`, `min`, `mins`, `minute`, `minutes`, `s`, `sec`, `secs`,
//!   `second`, `seconds`).
//! - Clock: `[[[days:]hours:]minutes:]seconds[.fraction]` (`3:20`, `1:02:03.5`).
//! - ISO 8601: `PT1H30M`, `P1DT2H`, `P2W`, `P0001-02-03T04:05:06`,
//!   `P00010203T040506`; a year is 365 days and a month 30.
//! - Constants: `very-short` (under a minute), `short` (1 to 5 minutes),
//!   `medium` (5 to 30), `long` (30 to 60), `very-long` (an hour or more).
//!
//! A value covers the precision of its last field, like a date: `5m` is 5:00
//! to 5:59.9999999, `3:20` one second.

use super::{Bounds, MAX_KNOWN, Span, ValueSet, parse_values};

const SECOND: u128 = 10_000_000;
const MINUTE: u128 = 60 * SECOND;
const HOUR: u128 = 60 * MINUTE;
const DAY: u128 = 24 * HOUR;

/// Reads a duration value list (with the comparison syntax of [`super`]);
/// `None` if it cannot be read.
pub fn parse_duration(text: &str) -> Option<ValueSet> {
    parse_values(text, duration, Bounds::Period)
}

fn duration(text: &str) -> Option<Span> {
    let s = text.trim().to_ascii_lowercase();
    let named = |lo: u128, hi: u128| Some(span(lo, hi - lo));
    match s.replace('-', "").as_str() {
        "veryshort" => return named(0, MINUTE),
        "short" => return named(MINUTE, 5 * MINUTE),
        "medium" => return named(5 * MINUTE, 30 * MINUTE),
        "long" => return named(30 * MINUTE, HOUR),
        "verylong" => {
            return Some(Span {
                lo: HOUR as u64,
                hi: MAX_KNOWN,
            });
        }
        _ => {}
    }
    if let Some(iso) = s.strip_prefix('p') {
        return iso8601(iso);
    }
    if s.contains(':') {
        return clock(&s);
    }
    units(&s)
}

/// `lo` and a length, clamped to known values.
fn span(lo: u128, len: u128) -> Span {
    let clamp = |v: u128| u64::try_from(v).map_or(MAX_KNOWN, |v| v.min(MAX_KNOWN));
    Span {
        lo: clamp(lo),
        hi: clamp(lo + len.max(1) - 1),
    }
}

fn digits(s: &str) -> Option<u128> {
    (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
        .then(|| s.parse().ok())
        .flatten()
}

/// `seconds[.fraction]`: ticks and the length of the last digit.
fn seconds(s: &str) -> Option<(u128, u128)> {
    match s.split_once('.') {
        None => Some((digits(s)? * SECOND, SECOND)),
        Some((int, frac)) => {
            if frac.is_empty() || frac.len() > 7 {
                return None;
            }
            let step = SECOND / 10u128.pow(frac.len() as u32);
            Some((digits(int)? * SECOND + digits(frac)? * step, step))
        }
    }
}

fn clock(s: &str) -> Option<Span> {
    let fields: Vec<&str> = s.split(':').collect();
    if fields.len() > 4 {
        return None;
    }
    let (last, rest) = fields.split_last()?;
    let (secs, step) = seconds(last)?;
    let scales = [MINUTE, HOUR, DAY];
    let mut total = secs;
    for (f, scale) in rest.iter().rev().zip(scales) {
        total = total.checked_add(digits(f)?.checked_mul(scale)?)?;
    }
    Some(span(total, step))
}

const UNITS: &[(&str, u128)] = &[
    ("d", DAY),
    ("day", DAY),
    ("days", DAY),
    ("h", HOUR),
    ("hour", HOUR),
    ("hours", HOUR),
    ("hr", HOUR),
    ("hrs", HOUR),
    ("m", MINUTE),
    ("min", MINUTE),
    ("mins", MINUTE),
    ("minute", MINUTE),
    ("minutes", MINUTE),
    ("s", SECOND),
    ("sec", SECOND),
    ("secs", SECOND),
    ("second", SECOND),
    ("seconds", SECOND),
];

/// `1h30m`, `90s`: numbers each followed by a unit, larger units first.
fn units(s: &str) -> Option<Span> {
    let mut rest = s;
    let mut total: u128 = 0;
    let mut last = u128::MAX;
    while !rest.is_empty() {
        let n_end = rest.find(|c: char| !c.is_ascii_digit())?;
        let n = digits(&rest[..n_end])?;
        let after = &rest[n_end..];
        let u_end = after
            .find(|c: char| c.is_ascii_digit())
            .unwrap_or(after.len());
        let &(_, unit) = UNITS.iter().find(|(w, _)| *w == &after[..u_end])?;
        if unit >= last {
            return None;
        }
        total = total.checked_add(n.checked_mul(unit)?)?;
        last = unit;
        rest = &after[u_end..];
    }
    (last != u128::MAX).then(|| span(total, last))
}

/// After the `P`: designators (`1Y2M3W4DT5H6M7S`) or the alternative
/// forms (`YYYY-MM-DDThh:mm:ss`, `YYYYMMDDThhmmss`).
fn iso8601(s: &str) -> Option<Span> {
    let (date, time) = match s.split_once('t') {
        Some((d, t)) => (d, Some(t)),
        None => (s, None),
    };
    if s.bytes().any(|b| b.is_ascii_alphabetic() && b != b't') {
        return designators(date, time.unwrap_or(""), time.is_some());
    }
    alternative(date, time)
}

fn designators(date: &str, time: &str, has_time: bool) -> Option<Span> {
    let read = |part: &str, table: &[(char, u128)]| -> Option<(u128, u128)> {
        let mut total = 0u128;
        let mut last = u128::MAX;
        let mut number = String::new();
        let mut next = 0;
        for c in part.chars() {
            if c.is_ascii_digit() {
                number.push(c);
                continue;
            }
            let i = table[next..].iter().position(|&(d, _)| d == c)? + next;
            let n = digits(&number)?;
            number.clear();
            total = total.checked_add(n.checked_mul(table[i].1)?)?;
            last = table[i].1;
            next = i + 1;
        }
        number.is_empty().then_some((total, last))
    };
    let (d, d_last) = read(
        date,
        &[
            ('y', 365 * DAY),
            ('m', 30 * DAY),
            ('w', 7 * DAY),
            ('d', DAY),
        ],
    )?;
    let (t, t_last) = read(time, &[('h', HOUR), ('m', MINUTE), ('s', SECOND)])?;
    let last = if t_last != u128::MAX { t_last } else { d_last };
    if last == u128::MAX || (has_time && t_last == u128::MAX) {
        return None;
    }
    Some(span(d.checked_add(t)?, last))
}

fn alternative(date: &str, time: Option<&str>) -> Option<Span> {
    let date_fields: Vec<&str> = if date.contains('-') {
        date.split('-').collect()
    } else if date.len() == 8 {
        vec![&date[..4], &date[4..6], &date[6..]]
    } else {
        return None;
    };
    let [y, mo, d] = date_fields.as_slice() else {
        return None;
    };
    let mut total = digits(y)? * 365 * DAY + digits(mo)? * 30 * DAY + digits(d)? * DAY;
    let mut last = DAY;
    if let Some(t) = time {
        let tf: Vec<&str> = if t.contains(':') {
            t.split(':').collect()
        } else if t.len() == 6 {
            vec![&t[..2], &t[2..4], &t[4..]]
        } else {
            return None;
        };
        let [h, m, s] = tf.as_slice() else {
            return None;
        };
        let (secs, step) = seconds(s)?;
        total += digits(h)? * HOUR + digits(m)? * MINUTE + secs;
        last = step;
    }
    Some(span(total, last))
}
