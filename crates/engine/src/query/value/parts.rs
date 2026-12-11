//! Parts of dates (DATE-015; `dmyear:`, `dmmonth:` ... in FN-001 to FN-003)
//! and dates with `*` wildcards (DATE-008).
//!
//! An entry's date is moved to local time with the zone's offset at that
//! instant and split into the part. The values of each part (D-044, VERIFY):
//!
//! | Part | Values |
//! |---|---|
//! | Year | `2024`, `2000..2010` |
//! | Month | `1` to `12`, month names (`december`, `dec`) |
//! | Day | `1` to `31`, also with an ordinal suffix (`1st`, `25th`) |
//! | Day of week | weekday names (`monday`, `mon`), or `0` (Sunday) to `6` (Saturday) |
//! | Hour | `0` to `23`, `10am`, `2pm` |
//! | Time | a time of day, covering its precision: `17:30` is that minute, `10am..2pm` runs to 14:59:59 |
//! | Date | a date value as for `dm:`, compared by local day |
//!
//! The comparison syntax of [`super`] applies (`dmhour:>12`,
//! `dmdow:monday..friday`). Dates past the year 9999 have no parts.

use super::date::{
    MONTHS, NS_PER_DAY, UNIX_EPOCH_TICKS, WEEKDAYS, civil_from_days, clock, days_from_civil,
    name_index, num,
};
use super::{Bounds, DateContext, MAX_KNOWN, Span, UNKNOWN, ValueSet, parse_date, parse_values};
use jiff::Timestamp;
use jiff::tz::TimeZone;

/// A part of a local date and time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DatePart {
    /// The year.
    Year,
    /// The month, 1 to 12.
    Month,
    /// The day of the month, 1 to 31.
    Day,
    /// The day of the week, 0 (Sunday) to 6 (Saturday).
    DayOfWeek,
    /// The hour, 0 to 23.
    Hour,
    /// The time of day in 100 ns ticks since midnight.
    Time,
    /// The day: days since 1601-01-01.
    Date,
}

const TICKS_PER_SECOND: u64 = 10_000_000;

/// The part of a FILETIME read in `zone`; [`UNKNOWN`] for an unknown date
/// and one past the year 9999.
pub(crate) fn part_of(zone: &TimeZone, ticks: u64, part: DatePart) -> u64 {
    match timestamp(ticks) {
        Some(ts) => split(local_ticks(ticks, zone.to_offset(ts).seconds()), part),
        None => UNKNOWN,
    }
}

/// The jiff timestamp of a known FILETIME that jiff can place (before the
/// year 10000).
fn timestamp(ticks: u64) -> Option<Timestamp> {
    if ticks > MAX_KNOWN {
        return None;
    }
    Timestamp::from_nanosecond((i128::from(ticks) - UNIX_EPOCH_TICKS) * 100).ok()
}

/// Local ticks since 1601-01-01 00:00 of a FILETIME at a UTC offset.
fn local_ticks(ticks: u64, offset_seconds: i32) -> i64 {
    ticks as i64 + i64::from(offset_seconds) * TICKS_PER_SECOND as i64
}

/// Days from 1601-01-01 to 1970-01-01.
const DAYS_1601_TO_1970: i64 = 134_774;
const TICKS_PER_DAY: i64 = 86_400 * TICKS_PER_SECOND as i64;

/// The part of a local time (ticks since 1601-01-01 00:00).
fn split(local: i64, part: DatePart) -> u64 {
    let days = local.div_euclid(TICKS_PER_DAY);
    let time = local.rem_euclid(TICKS_PER_DAY);
    let civil = || civil_from_days(days - DAYS_1601_TO_1970);
    match part {
        DatePart::Year => civil().0.max(0) as u64,
        DatePart::Month => u64::from(civil().1),
        DatePart::Day => u64::from(civil().2),
        // 1601-01-01 was a Monday.
        DatePart::DayOfWeek => (days + 1).rem_euclid(7) as u64,
        DatePart::Hour => (time / (3600 * TICKS_PER_SECOND as i64)) as u64,
        DatePart::Time => time as u64,
        DatePart::Date => days.max(0) as u64,
    }
}

/// A zone's UTC offsets from 1900 to 2200, precomputed once per query so
/// a date part costs a binary search instead of a zone lookup per entry.
/// Dates outside that range ask the zone.
#[derive(Clone, Debug)]
pub(crate) struct LocalOffsets {
    zone: TimeZone,
    /// FILETIMEs where an offset starts, ascending; the first is 1900.
    starts: Vec<u64>,
    /// The offset in seconds from each start.
    seconds: Vec<i32>,
    /// The end of the table (2200).
    end: u64,
    /// The first FILETIME without parts (10000-01-01).
    limit: u64,
    /// For each bucket of `1 << BUCKET_SHIFT` ticks from the first start:
    /// the index of the offset at the bucket's start. Offsets change at
    /// most once or twice within a bucket.
    buckets: Vec<u32>,
}

/// About ten days per bucket.
const BUCKET_SHIFT: u32 = 43;

impl LocalOffsets {
    pub(crate) fn new(zone: &TimeZone) -> Self {
        let ticks = |y: i64| -> u64 {
            let ns = i128::from(days_from_civil(y, 1, 1)) * NS_PER_DAY;
            (ns / 100 + UNIX_EPOCH_TICKS) as u64
        };
        let (start, end, limit) = (ticks(1900), ticks(2200), ticks(10_000));
        let mut starts = vec![start];
        let mut seconds = Vec::new();
        if let Some(ts) = timestamp(start) {
            seconds.push(zone.to_offset(ts).seconds());
            for t in zone.following(ts) {
                let at = (t.timestamp().as_nanosecond() / 100 + UNIX_EPOCH_TICKS) as u64;
                if at >= end {
                    break;
                }
                starts.push(at);
                seconds.push(t.offset().seconds());
            }
        }
        let buckets = (0..=(end - start) >> BUCKET_SHIFT)
            .map(|b| {
                let at = start + (b << BUCKET_SHIFT);
                (starts.partition_point(|&s| s <= at) - 1) as u32
            })
            .collect();
        Self {
            zone: zone.clone(),
            starts,
            seconds,
            end,
            limit,
            buckets,
        }
    }

    /// [`part_of`] through the table.
    pub(crate) fn part(&self, ticks: u64, part: DatePart) -> u64 {
        if ticks >= self.limit {
            return UNKNOWN;
        }
        let offset = if ticks >= self.starts[0] && ticks < self.end && !self.seconds.is_empty() {
            let mut i = self.buckets[((ticks - self.starts[0]) >> BUCKET_SHIFT) as usize] as usize;
            while i + 1 < self.starts.len() && self.starts[i + 1] <= ticks {
                i += 1;
            }
            self.seconds[i]
        } else {
            match timestamp(ticks) {
                Some(ts) => self.zone.to_offset(ts).seconds(),
                None => return UNKNOWN,
            }
        };
        split(local_ticks(ticks, offset), part)
    }
}

/// Reads a part's value list (see the module docs).
pub(crate) fn parse_part(text: &str, part: DatePart, ctx: &DateContext) -> Option<ValueSet> {
    // A time range ends at its end time (Everything: `dmtime:9am..5pm`
    // stops at 17:00:00); a date range covers its last day.
    let bounds = match part {
        DatePart::Date => Bounds::Period,
        _ => Bounds::Exact,
    };
    parse_values(text, |v| scalar(v, part, ctx), bounds)
}

fn scalar(v: &str, part: DatePart, ctx: &DateContext) -> Option<Span> {
    let s = v.trim().to_ascii_lowercase();
    let within = |n: i64, lo: i64, hi: i64| (lo..=hi).contains(&n).then(|| Span::exact(n as u64));
    match part {
        DatePart::Year => within(num(&s)?, 1, 9999),
        DatePart::Month => {
            let n = name_index(MONTHS, &s).map_or_else(|| num(&s), |i| Some(i as i64 + 1))?;
            within(n, 1, 12)
        }
        DatePart::Day => within(num(strip_ordinal(&s))?, 1, 31),
        DatePart::DayOfWeek => {
            let n =
                name_index(WEEKDAYS, &s).map_or_else(|| num(&s), |i| Some((i as i64 + 1) % 7))?;
            within(n, 0, 6)
        }
        DatePart::Hour => {
            let h = match twelve_hour(&s) {
                Some((body, pm)) => from_twelve(num(body)?, pm)?,
                None => num(&s)?,
            };
            within(h, 0, 23)
        }
        DatePart::Time => time_of_day(&s),
        DatePart::Date => {
            let span = parse_date(&s, ctx)?;
            let lo = part_of(ctx.zone(), span.lo, DatePart::Date);
            let hi = part_of(ctx.zone(), span.hi, DatePart::Date);
            (lo != UNKNOWN && hi != UNKNOWN).then_some(Span { lo, hi })
        }
    }
}

/// `25th` → `25` (only after a digit).
fn strip_ordinal(s: &str) -> &str {
    ["st", "nd", "rd", "th"]
        .iter()
        .find_map(|suffix| {
            s.strip_suffix(suffix)
                .filter(|rest| rest.ends_with(|c: char| c.is_ascii_digit()))
        })
        .unwrap_or(s)
}

/// Splits `10am` / `2:30pm` into the clock and whether it is after noon.
fn twelve_hour(s: &str) -> Option<(&str, bool)> {
    s.strip_suffix("am")
        .map(|b| (b.trim_end(), false))
        .or_else(|| s.strip_suffix("pm").map(|b| (b.trim_end(), true)))
}

/// A 12-hour clock hour (1 to 12) on the 24-hour clock.
fn from_twelve(h: i64, pm: bool) -> Option<i64> {
    (1..=12)
        .contains(&h)
        .then_some(h % 12 + if pm { 12 } else { 0 })
}

/// `hh[:mm[:ss[.fff]]]` (also `hhmm`), with an optional `am`/`pm`: the
/// ticks since midnight it covers.
fn time_of_day(s: &str) -> Option<Span> {
    let (body, half) = match twelve_hour(s) {
        Some((b, pm)) => (b, Some(pm)),
        None => (s, None),
    };
    // `9am`, `9:30`: a one-digit hour.
    let padded;
    let body = if body.find([':', '.']).unwrap_or(body.len()) == 1 {
        padded = format!("0{body}");
        padded.as_str()
    } else {
        body
    };
    let (mut secs, (ns, step), unit) = clock(body)?;
    if let Some(pm) = half {
        let h = from_twelve(secs / 3600, pm)?;
        secs = h * 3600 + secs % 3600;
    }
    let lo = secs as u64 * TICKS_PER_SECOND + (ns / 100) as u64;
    let len = match step {
        Some(step) => (step / 100).max(1) as u64,
        None => (unit.fixed_ns()? / 100) as u64,
    };
    Some(Span {
        lo,
        hi: lo + len - 1,
    })
}

/// A date with `*` for some of its fields (`2024-*-25`, `*-12-25T10`): the
/// parts it fixes, each with its value. `None` without a `*` or when it is
/// not such a date. An hour fixes the hour; an hour with minutes (and
/// seconds) fixes the time of day to that precision.
pub(crate) fn wildcard_date(text: &str) -> Option<Vec<(DatePart, Span)>> {
    let s = text.trim().to_ascii_lowercase();
    if !s.contains('*') {
        return None;
    }
    let (date, time) = match s.find(['t', ' ']) {
        Some(i) => (&s[..i], Some(&s[i + 1..])),
        None => (s.as_str(), None),
    };
    let field = |f: &str, digits: std::ops::RangeInclusive<usize>, lo: i64, hi: i64| {
        if f == "*" {
            Some(None)
        } else if digits.contains(&f.len()) {
            let n = num(f)?;
            (lo..=hi).contains(&n).then_some(Some(n as u64))
        } else {
            None
        }
    };
    let mut parts = Vec::new();
    let fields: Vec<&str> = date.split('-').collect();
    if fields.len() > 3 {
        return None;
    }
    let date_parts = [
        (DatePart::Year, 4..=4, 1, 9999),
        (DatePart::Month, 1..=2, 1, 12),
        (DatePart::Day, 1..=2, 1, 31),
    ];
    for (f, (part, digits, lo, hi)) in fields.iter().zip(date_parts) {
        if let Some(v) = field(f, digits, lo, hi)? {
            parts.push((part, Span::exact(v)));
        }
    }
    if let Some(time) = time {
        if fields.len() != 3 {
            return None;
        }
        let tf: Vec<&str> = time.split(':').collect();
        if tf.is_empty() || tf.len() > 3 {
            return None;
        }
        let limits = [23, 59, 59];
        let values: Vec<Option<u64>> = tf
            .iter()
            .zip(limits)
            .map(|(f, hi)| field(f, 2..=2, 0, hi))
            .collect::<Option<_>>()?;
        let fixed = values.iter().take_while(|v| v.is_some()).count();
        if values[fixed..].iter().any(Option::is_some) {
            return None;
        }
        let v = |i: usize| values[i].unwrap_or(0);
        match fixed {
            0 => {}
            1 => parts.push((DatePart::Hour, Span::exact(v(0)))),
            n => {
                let secs = v(0) * 3600 + v(1) * 60 + if n == 3 { v(2) } else { 0 };
                let len = if n == 3 { 1 } else { 60 };
                let lo = secs * TICKS_PER_SECOND;
                parts.push((
                    DatePart::Time,
                    Span {
                        lo,
                        hi: lo + len * TICKS_PER_SECOND - 1,
                    },
                ));
            }
        }
    }
    Some(parts)
}
