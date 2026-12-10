//! Date values (PARITY 1.8), read in the local time zone.
//!
//! Every date is a period: `2024` is all of 2024, `today` is today from
//! midnight to midnight, `2024-05-06T10:30` is one minute. Arithmetic runs on
//! local civil time ("local nanoseconds" since 1970-01-01 00:00); the ends of
//! a period are then converted to FILETIMEs with the time zone's rules, so a
//! day across a DST change is 23 or 25 hours long.
//!
//! Relative keywords (DATE-004, D-042, VERIFY):
//!
//! - `this<unit>`, `current<unit>`: the calendar unit containing now.
//! - `last[N]<unit>`, `prev[N]<unit>`, `previous[N]<unit>`: the N whole units
//!   before the current one (`lastweek` = the previous calendar week).
//! - `next[N]<unit>`, `coming[N]<unit>`: the N whole units after it.
//! - `past[N]<unit>`, `in-the-last-[N]<unit>`, `N<unit>`: from now minus N
//!   units to now (`pastweek`, `7days`).
//!
//! Weeks start on [`DateContext`]'s first day of the week (Monday unless
//! set); `D/M/Y` versus `M/D/Y` follows its [`DateOrder`]. Both come from
//! the Windows locale in Everything; Glass Finder does not read the locale
//! yet (D-042).

use super::{MAX_KNOWN, Span};
use jiff::Timestamp;
use jiff::civil::DateTime;
use jiff::tz::{Offset, TimeZone};

/// FILETIME ticks (100 ns since 1601 UTC) at 1970-01-01 UTC.
pub(super) const UNIX_EPOCH_TICKS: i128 = 116_444_736_000_000_000;
pub(super) const NS_PER_SECOND: i128 = 1_000_000_000;
pub(super) const NS_PER_DAY: i128 = 86_400 * NS_PER_SECOND;

/// The order of day, month and year in `a/b/c` dates (DATE-007).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DateOrder {
    /// `31/12/2024` (and `31.12.2024`).
    #[default]
    DayMonthYear,
    /// `12/31/2024`.
    MonthDayYear,
    /// `2024/12/31` (also read for any 4-digit first part).
    YearMonthDay,
}

/// What date values are read against: now, the time zone, the first day of
/// the week and the date order. [`DateContext::system`] gives the machine's;
/// tests use [`DateContext::fixed`].
#[derive(Clone, Debug)]
pub struct DateContext {
    now: u64,
    tz: TimeZone,
    week_start: u8,
    order: DateOrder,
}

impl DateContext {
    /// Now in the system time zone; weeks start on Monday; day-month-year.
    pub fn system() -> Self {
        Self {
            now: to_ticks(Timestamp::now()),
            tz: TimeZone::system(),
            week_start: 0,
            order: DateOrder::default(),
        }
    }

    /// A fixed `now` (FILETIME) in a zone `utc_offset_seconds` east of UTC.
    pub fn fixed(now: u64, utc_offset_seconds: i32) -> Self {
        let tz = Offset::from_seconds(utc_offset_seconds).map_or(TimeZone::UTC, TimeZone::fixed);
        Self {
            now,
            tz,
            week_start: 0,
            order: DateOrder::default(),
        }
    }

    /// A fixed `now` (FILETIME) in a time zone given by its IANA name
    /// (`Europe/Berlin`); `None` when the zone database does not know it.
    pub fn in_zone(now: u64, zone: &str) -> Option<Self> {
        Some(Self {
            now,
            tz: TimeZone::get(zone).ok()?,
            week_start: 0,
            order: DateOrder::default(),
        })
    }

    /// Weeks start on this day: 0 = Monday ... 6 = Sunday.
    #[must_use]
    pub fn with_first_day_of_week(mut self, day: u8) -> Self {
        self.week_start = day % 7;
        self
    }

    /// The order of `a/b/c` dates.
    #[must_use]
    pub fn with_date_order(mut self, order: DateOrder) -> Self {
        self.order = order;
        self
    }

    /// Now, as a FILETIME.
    pub fn now(&self) -> u64 {
        self.now
    }

    /// The time zone dates are read in.
    pub(crate) fn zone(&self) -> &TimeZone {
        &self.tz
    }

    /// The first day of the week: 0 = Monday ... 6 = Sunday.
    pub fn first_day_of_week(&self) -> u8 {
        self.week_start
    }

    /// The order of `a/b/c` dates.
    pub fn date_order(&self) -> DateOrder {
        self.order
    }

    /// Local time of a FILETIME, as local nanoseconds.
    fn local(&self, ticks: u64) -> i128 {
        let ns = (i128::from(ticks) - UNIX_EPOCH_TICKS) * 100;
        let Ok(ts) = Timestamp::from_nanosecond(ns) else {
            return ns;
        };
        let dt = self.tz.to_datetime(ts);
        let days = days_from_civil(
            i64::from(dt.year()),
            dt.month().unsigned_abs(),
            dt.day().unsigned_abs(),
        );
        i128::from(days) * NS_PER_DAY
            + (i128::from(dt.hour()) * 3600
                + i128::from(dt.minute()) * 60
                + i128::from(dt.second()))
                * NS_PER_SECOND
            + i128::from(dt.subsec_nanosecond())
    }

    /// The FILETIME of a local time, clamped to known values.
    fn ticks(&self, local: i128) -> u64 {
        let days = local.div_euclid(NS_PER_DAY);
        let rem = local.rem_euclid(NS_PER_DAY);
        let Ok(days) = i64::try_from(days) else {
            return if local < 0 { 0 } else { MAX_KNOWN };
        };
        let (y, m, d) = civil_from_days(days);
        let secs = rem / NS_PER_SECOND;
        let dt = i16::try_from(y).ok().and_then(|y| {
            DateTime::new(
                y,
                m as i8,
                d as i8,
                (secs / 3600) as i8,
                (secs / 60 % 60) as i8,
                (secs % 60) as i8,
                (rem % NS_PER_SECOND) as i32,
            )
            .ok()
        });
        match dt.and_then(|dt| self.tz.to_timestamp(dt).ok()) {
            Some(ts) => to_ticks(ts),
            None if y < 1601 => 0,
            None => MAX_KNOWN,
        }
    }

    /// The period `[start, end)` in local time as a span of FILETIMEs.
    fn period(&self, start: i128, end: i128) -> Span {
        let lo = self.ticks(start);
        let hi = self.ticks(end).saturating_sub(1).max(lo);
        Span { lo, hi }
    }
}

fn to_ticks(ts: Timestamp) -> u64 {
    let t = ts.as_nanosecond() / 100 + UNIX_EPOCH_TICKS;
    u64::try_from(t).map_or(if t < 0 { 0 } else { MAX_KNOWN }, |t| t.min(MAX_KNOWN))
}

// ----- civil calendar ---------------------------------------------------------

/// Days since 1970-01-01 of a proleptic Gregorian date.
pub(super) fn days_from_civil(y: i64, m: u8, d: u8) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (i64::from(m) + 9) % 12;
    let doy = (153 * mp + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The date of a day number from [`days_from_civil`].
pub(super) fn civil_from_days(z: i64) -> (i64, u8, u8) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u8;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u8;
    let y = yoe + era * 400;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn days_in_month(y: i64, m: u8) -> u8 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        _ => 28,
    }
}

/// Local nanoseconds of a date and time.
fn local_of(y: i64, m: u8, d: u8, secs: i64, ns: i64) -> i128 {
    i128::from(days_from_civil(y, m, d)) * NS_PER_DAY
        + i128::from(secs) * NS_PER_SECOND
        + i128::from(ns)
}

/// Calendar units of relative dates and of precision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Unit {
    Year,
    Quarter,
    Month,
    Week,
    Day,
    Hour,
    Minute,
    Second,
}

impl Unit {
    pub(super) fn fixed_ns(self) -> Option<i128> {
        match self {
            Self::Week => Some(7 * NS_PER_DAY),
            Self::Day => Some(NS_PER_DAY),
            Self::Hour => Some(3600 * NS_PER_SECOND),
            Self::Minute => Some(60 * NS_PER_SECOND),
            Self::Second => Some(NS_PER_SECOND),
            Self::Year | Self::Quarter | Self::Month => None,
        }
    }

    fn months(self) -> i64 {
        match self {
            Self::Year => 12,
            Self::Quarter => 3,
            _ => 1,
        }
    }
}

/// The start of the unit containing `t`.
fn start_of(unit: Unit, t: i128, week_start: u8) -> i128 {
    let day = t.div_euclid(NS_PER_DAY);
    match unit {
        Unit::Week => {
            // 1970-01-01 was a Thursday: weekday 3 with Monday = 0.
            let wd = (day + 3).rem_euclid(7);
            let back = (wd - i128::from(week_start)).rem_euclid(7);
            (day - back) * NS_PER_DAY
        }
        Unit::Year | Unit::Quarter | Unit::Month => {
            let (y, m, _) = civil_from_days(day as i64);
            let m = match unit {
                Unit::Year => 1,
                Unit::Quarter => (m - 1) / 3 * 3 + 1,
                _ => m,
            };
            local_of(y, m, 1, 0, 0)
        }
        _ => {
            let n = unit.fixed_ns().unwrap_or(NS_PER_DAY);
            t.div_euclid(n) * n
        }
    }
}

/// `t` plus `n` units; months clamp the day (31 January + 1 month = 28 or
/// 29 February).
fn add(unit: Unit, t: i128, n: i64) -> i128 {
    if let Some(len) = unit.fixed_ns() {
        return t + len * i128::from(n);
    }
    let day = t.div_euclid(NS_PER_DAY);
    let time = t.rem_euclid(NS_PER_DAY);
    let (y, m, d) = civil_from_days(day as i64);
    let total = y * 12 + i64::from(m) - 1 + n * unit.months();
    let (y, m) = (total.div_euclid(12), (total.rem_euclid(12) + 1) as u8);
    local_of(y, m, d.min(days_in_month(y, m)), 0, 0) + time
}

// ----- parsing ------------------------------------------------------------------

pub(super) const MONTHS: &[&str] = &[
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];
pub(super) const WEEKDAYS: &[&str] = &[
    "monday",
    "tuesday",
    "wednesday",
    "thursday",
    "friday",
    "saturday",
    "sunday",
];

/// Reads one date (see the module docs). `None` if it is not a date.
pub(crate) fn parse_date(text: &str, ctx: &DateContext) -> Option<Span> {
    let s = text.trim().to_ascii_lowercase();
    let now = ctx.local(ctx.now);
    let today = start_of(Unit::Day, now, ctx.week_start);
    let day = |offset: i64| {
        let d = add(Unit::Day, today, offset);
        ctx.period(d, add(Unit::Day, d, 1))
    };
    let to_now = |unit: Unit| Span {
        lo: ctx.ticks(start_of(unit, now, ctx.week_start)),
        hi: ctx.now,
    };
    match s.as_str() {
        "today" => return Some(day(0)),
        "yesterday" => return Some(day(-1)),
        "tomorrow" => return Some(day(1)),
        "now" => return Some(Span::exact(ctx.now)),
        "mtd" => return Some(to_now(Unit::Month)),
        "qtd" => return Some(to_now(Unit::Quarter)),
        "ytd" => return Some(to_now(Unit::Year)),
        _ => {}
    }
    if let Some(m) = name_index(MONTHS, &s) {
        let (y, _, _) = civil_from_days(today.div_euclid(NS_PER_DAY) as i64);
        let start = local_of(y, m as u8 + 1, 1, 0, 0);
        return Some(ctx.period(start, add(Unit::Month, start, 1)));
    }
    if let Some(wd) = name_index(WEEKDAYS, &s) {
        // The most recent such day, today included.
        let today_wd = (today.div_euclid(NS_PER_DAY) + 3).rem_euclid(7);
        let back = (today_wd - wd as i128).rem_euclid(7);
        return Some(day(-(back as i64)));
    }
    if let Some(span) = relative(&s, now, ctx) {
        return Some(span);
    }
    absolute(&s, ctx)
}

/// Full names and their 3-letter forms.
pub(super) fn name_index(names: &[&str], s: &str) -> Option<usize> {
    names
        .iter()
        .position(|n| *n == s || (s.len() == 3 && n.starts_with(s)))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Relative {
    This,
    Last,
    Next,
    Past,
}

const RELATIVE_PREFIXES: &[(&str, Relative)] = &[
    ("in-the-last", Relative::Past),
    ("inthelast", Relative::Past),
    ("previous", Relative::Last),
    ("current", Relative::This),
    ("coming", Relative::Next),
    ("past", Relative::Past),
    ("prev", Relative::Last),
    ("last", Relative::Last),
    ("next", Relative::Next),
    ("this", Relative::This),
];

const UNIT_WORDS: &[(&str, Unit)] = &[
    ("year", Unit::Year),
    ("yr", Unit::Year),
    ("month", Unit::Month),
    ("week", Unit::Week),
    ("day", Unit::Day),
    ("hour", Unit::Hour),
    ("hr", Unit::Hour),
    ("minute", Unit::Minute),
    ("min", Unit::Minute),
    ("second", Unit::Second),
    ("sec", Unit::Second),
];

fn relative(s: &str, now: i128, ctx: &DateContext) -> Option<Span> {
    let (kind, rest) = RELATIVE_PREFIXES
        .iter()
        .find_map(|&(p, k)| s.strip_prefix(p).map(|r| (Some(k), r)))
        .unwrap_or((None, s));
    let rest = rest.strip_prefix('-').unwrap_or(rest);
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    let n: Option<i64> = if digits == 0 {
        None
    } else {
        Some(rest[..digits].parse().ok()?)
    };
    let word = rest[digits..].strip_prefix('-').unwrap_or(&rest[digits..]);
    let word = word.strip_suffix('s').unwrap_or(word);
    let &(_, unit) = UNIT_WORDS.iter().find(|(w, _)| *w == word)?;
    let current = start_of(unit, now, ctx.week_start);
    let span = match (kind, n) {
        (None, None) => return None,
        (Some(Relative::This), None | Some(1)) => ctx.period(current, add(unit, current, 1)),
        (Some(Relative::This), _) => return None,
        (Some(Relative::Last), n) => ctx.period(add(unit, current, -n.unwrap_or(1)), current),
        (Some(Relative::Next), n) => {
            let start = add(unit, current, 1);
            ctx.period(start, add(unit, start, n.unwrap_or(1)))
        }
        (Some(Relative::Past) | None, n) => Span {
            lo: ctx.ticks(add(unit, now, -n.unwrap_or(1))),
            hi: ctx.now,
        },
    };
    Some(span)
}

/// Absolute dates (DATE-006 to DATE-012), with an optional time after `T`
/// or a space.
fn absolute(s: &str, ctx: &DateContext) -> Option<Span> {
    if let Some(hex) = s.strip_prefix("0x") {
        return u64::from_str_radix(hex, 16)
            .ok()
            .map(|v| Span::exact(v.min(MAX_KNOWN)));
    }
    let (date, time) = match s.find(['t', ' ']) {
        Some(i) => (&s[..i], Some(s[i + 1..].trim())),
        None => (s, None),
    };
    let all_digits = !date.is_empty() && date.bytes().all(|b| b.is_ascii_digit());
    let (y, m, d, unit) = if all_digits {
        match (date.len(), time) {
            (n, None) if n >= 9 => {
                return date
                    .parse::<u64>()
                    .ok()
                    .map(|v| Span::exact(v.min(MAX_KNOWN)));
            }
            (8, _) => (
                num(&date[..4])?,
                num(&date[4..6])?,
                num(&date[6..])?,
                Unit::Day,
            ),
            (6, _) => (
                2000 + num(&date[..2])?,
                num(&date[2..4])?,
                num(&date[4..])?,
                Unit::Day,
            ),
            (5, None) => {
                // Excel serial: day 1 is 1900-01-01, counted from 1899-12-30.
                let days = days_from_civil(1899, 12, 30) + num(date)?;
                let (y, m, d) = civil_from_days(days);
                (y, i64::from(m), i64::from(d), Unit::Day)
            }
            (4, None) => (num(date)?, 1, 1, Unit::Year),
            (2, None) => (2000 + num(date)?, 1, 1, Unit::Year),
            _ => return None,
        }
    } else {
        separated(date, ctx.order)?
    };
    let m8 = u8::try_from(m).ok().filter(|m| (1..=12).contains(m))?;
    let d8 = u8::try_from(d)
        .ok()
        .filter(|&d| d >= 1 && d <= days_in_month(y, m8))?;
    if !(1..=9999).contains(&y) {
        return None;
    }
    let (secs, ns, unit) = match time {
        Some(t) if unit == Unit::Day => clock(t)?,
        Some(_) => return None,
        None => (0, (0, None), unit),
    };
    let start = local_of(y, m8, d8, secs, ns.0);
    let end = match ns.1 {
        Some(step) => start + step,
        None => add(unit, start, 1),
    };
    Some(ctx.period(start, end))
}

pub(super) fn num(s: &str) -> Option<i64> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

/// `YYYY-MM[-DD]`, `MM/YYYY`, `YYYY/MM`, `a/b/c` by the date order; `-`,
/// `/` and `.` separate (one kind per date).
fn separated(date: &str, order: DateOrder) -> Option<(i64, i64, i64, Unit)> {
    let sep = date.chars().find(|c| matches!(c, '-' | '/' | '.'))?;
    let parts: Vec<&str> = date.split(sep).collect();
    let year = |s: &str| -> Option<i64> {
        match s.len() {
            4 => num(s),
            2 => Some(2000 + num(s)?),
            _ => None,
        }
    };
    let small = |s: &str| -> Option<i64> { (1..=2).contains(&s.len()).then(|| num(s)).flatten() };
    match parts.as_slice() {
        [a, b] if a.len() == 4 => Some((num(a)?, small(b)?, 1, Unit::Month)),
        [a, b] if b.len() == 4 => Some((num(b)?, small(a)?, 1, Unit::Month)),
        [a, b, c] if a.len() == 4 => Some((num(a)?, small(b)?, small(c)?, Unit::Day)),
        [a, b, c] => match order {
            DateOrder::DayMonthYear => Some((year(c)?, small(b)?, small(a)?, Unit::Day)),
            DateOrder::MonthDayYear => Some((year(c)?, small(a)?, small(b)?, Unit::Day)),
            DateOrder::YearMonthDay => Some((year(a)?, small(b)?, small(c)?, Unit::Day)),
        },
        _ => None,
    }
}

/// `hh[:mm[:ss[.fff]]]` or `hh[mm[ss[.fff]]]`: seconds of the day,
/// nanoseconds and (for a fraction) its step, and the precision unit.
pub(super) fn clock(t: &str) -> Option<(i64, (i64, Option<i128>), Unit)> {
    let (main, frac) = match t.split_once('.') {
        Some((m, f)) => (m, Some(f)),
        None => (t, None),
    };
    let fields: Vec<&str> = if main.contains(':') {
        main.split(':').collect()
    } else {
        main.as_bytes()
            .chunks(2)
            .map(|c| std::str::from_utf8(c).unwrap_or(""))
            .collect()
    };
    if fields.is_empty()
        || fields.len() > 3
        || fields.iter().any(|f| f.len() != 2 && !main.contains(':'))
    {
        return None;
    }
    let values: Vec<i64> = fields.iter().map(|f| num(f)).collect::<Option<_>>()?;
    let limits = [23, 59, 59];
    if values.iter().zip(limits).any(|(&v, l)| v > l) {
        return None;
    }
    let get = |i: usize| values.get(i).copied().unwrap_or(0);
    let secs = get(0) * 3600 + get(1) * 60 + get(2);
    let unit = [Unit::Hour, Unit::Minute, Unit::Second][values.len() - 1];
    match frac {
        None => Some((secs, (0, None), unit)),
        Some(f) => {
            if values.len() != 3 || f.is_empty() || f.len() > 9 {
                return None;
            }
            let digits = num(f)?;
            let scale = 10i64.pow(9 - f.len() as u32);
            Some((secs, (digits * scale, Some(i128::from(scale))), unit))
        }
    }
}
