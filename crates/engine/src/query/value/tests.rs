use super::*;
use jiff::civil::DateTime;
use jiff::tz::{Offset, TimeZone};

const KB: u64 = 1024;
const MB: u64 = 1024 * 1024;

fn size(text: &str) -> Option<ValueSet> {
    parse_values(text, parse_size, Bounds::Exact)
}

fn ranges(set: &Option<ValueSet>) -> Vec<(u64, u64)> {
    set.as_ref().expect("valid value").ranges().to_vec()
}

#[test]
fn size_units_and_precision() {
    // SIZE-001, SIZE-002, SIZE-008, CMP-001
    assert_eq!(parse_size("65536"), Some(Span::exact(65536)));
    assert_eq!(
        parse_size("1kb"),
        Some(Span {
            lo: KB,
            hi: 2 * KB - 1
        })
    );
    assert_eq!(
        parse_size("1 KB"),
        Some(Span {
            lo: KB,
            hi: 2 * KB - 1
        })
    );
    assert_eq!(parse_size("1KiB"), parse_size("1kb"));
    assert_eq!(
        parse_size("2m"),
        Some(Span {
            lo: 2 * MB,
            hi: 3 * MB - 1
        })
    );
    let tenth = MB / 10;
    assert_eq!(
        parse_size("1.5mb"),
        Some(Span {
            lo: MB + MB / 2,
            hi: MB + MB / 2 + tenth - 1
        })
    );
    assert_eq!(parse_size("1gb").map(|s| s.lo), Some(1 << 30));
    assert_eq!(parse_size("1.5"), None, "decimals need a unit");
    assert_eq!(parse_size("mb"), None);
    assert_eq!(parse_size("1xb"), None);
    assert_eq!(
        parse_size("99999999999999999999eb").map(|s| s.hi),
        Some(MAX_KNOWN)
    );
}

#[test]
fn named_sizes() {
    // SIZE-005
    assert_eq!(parse_size("empty"), Some(Span::exact(0)));
    assert_eq!(parse_size("Tiny"), Some(Span { lo: 1, hi: 10 * KB }));
    assert_eq!(
        parse_size("medium"),
        Some(Span {
            lo: 100 * KB + 1,
            hi: MB
        })
    );
    assert_eq!(parse_size("gigantic").map(|s| s.hi), Some(MAX_KNOWN));
}

#[test]
fn comparisons_ranges_and_lists() {
    // CMP-002 to CMP-008
    assert_eq!(ranges(&size("1kb")), [(KB, 2 * KB - 1)]);
    assert_eq!(ranges(&size("=1kb")), [(KB, KB)]);
    assert_eq!(ranges(&size("==1kb")), [(KB, KB)]);
    assert_eq!(ranges(&size("<1kb")), [(0, KB - 1)]);
    assert_eq!(ranges(&size("<=1kb")), [(0, KB)]);
    assert_eq!(ranges(&size(">1kb")), [(KB + 1, MAX_KNOWN)]);
    assert_eq!(ranges(&size(">=1kb")), [(KB, MAX_KNOWN)]);
    assert_eq!(ranges(&size("!=1kb")), [(0, KB - 1), (KB + 1, MAX_KNOWN)]);
    assert_eq!(ranges(&size("!1kb")), [(0, KB - 1), (2 * KB, MAX_KNOWN)]);
    assert_eq!(ranges(&size("<0")), []);
    assert_eq!(ranges(&size("1kb..2kb")), [(KB, 2 * KB)]);
    assert_eq!(ranges(&size("2kb..1kb")), [(KB, 2 * KB)]);
    assert_eq!(ranges(&size("20mb-30mb")), [(20 * MB, 30 * MB)]);
    assert_eq!(ranges(&size("1;3;2")), [(1, 3)], "adjacent ranges merge");
    assert_eq!(ranges(&size("<10;>100")), [(0, 9), (101, MAX_KNOWN)]);
    assert_eq!(ranges(&size("")), [(1, MAX_KNOWN)], "empty: any non-zero");
    let unknown = size("unknown").expect("valid");
    assert!(unknown.ranges().is_empty() && unknown.matches_unknown());
    let both = size("0;UNKNOWN").expect("valid");
    assert!(both.contains(0) && both.contains(UNKNOWN) && !both.contains(1));
    assert!(!size(">=0").expect("valid").contains(UNKNOWN));
    assert_eq!(size("1kb;abc"), None, "one bad item spoils the value");
    assert_eq!(size("abc"), None);
}

#[test]
fn subsets() {
    let s = |t| size(t).expect("valid");
    assert!(s(">10").is_subset_of(&s(">1")));
    assert!(!s(">1").is_subset_of(&s(">10")));
    assert!(s("5;7").is_subset_of(&s("1..10")));
    assert!(!s("unknown").is_subset_of(&s(">=0")));
    assert!(s("unknown").is_subset_of(&s("unknown;1")));
}

#[test]
fn attributes() {
    // ATTR-001 to ATTR-003
    let t = |text| parse_attributes(text).expect("valid");
    let (r, h, s, a, d) = (0x1, 0x2, 0x4, 0x20, 0x10);
    assert!(t("RH").matches(Some(r | h | a)));
    assert!(!t("RH").matches(Some(r | a)));
    assert!(t("rash").matches(Some(r | a | s | h)));
    assert!(t("D").matches(Some(d)));
    assert!(t("0x200").matches(Some(0x220)));
    assert!(t("512").matches(Some(0x200)));
    // A `!` in the value is ignored, as in Everything (M3.2c).
    assert!(!t("!H").matches(Some(a)));
    assert!(t("!H").matches(Some(h)));
    assert!(t("H;S").matches(Some(s)));
    assert!(t("").matches(Some(a)), "empty: any attribute");
    assert!(!t("").matches(Some(0)));
    assert!(!t("A").matches(None), "unknown never matches");
    assert_eq!(parse_attributes("Q"), None);
    assert_eq!(parse_attributes("0xZZ"), None);
}

#[test]
fn extensions() {
    // FN-042, FN-043
    let l = |text| ExtTest::list(text, true, false, false).extensions;
    assert_eq!(l("jpg;*.png;.gif;*bmp"), ["jpg", "png", "gif", "bmp"]);
    assert_eq!(l(""), [""]);
    assert_eq!(l("*"), ["*"]);
    assert_eq!(
        ExtTest::single("a;b", true, false, false).extensions,
        ["a;b"]
    );
    assert_eq!(extension_of(b"report.pdf"), b"pdf");
    assert_eq!(extension_of(b"archive.tar.gz"), b"gz");
    assert_eq!(extension_of(b".gitignore"), b"gitignore");
    assert_eq!(extension_of(b"README"), b"");
    assert_eq!(extension_of(b"name."), b"");
}

// ----- dates -------------------------------------------------------------------

/// FILETIME of a civil time at a fixed UTC offset (hours), via jiff.
fn ft_at(offset: i8, y: i16, m: i8, d: i8, h: i8, mi: i8, s: i8) -> u64 {
    let tz = TimeZone::fixed(Offset::constant(offset));
    let dt = DateTime::new(y, m, d, h, mi, s, 0).expect("valid date");
    let ns = tz.to_timestamp(dt).expect("in range").as_nanosecond();
    u64::try_from(ns / 100 + 116_444_736_000_000_000).expect("after 1601")
}

fn ft(y: i16, m: i8, d: i8, h: i8, mi: i8, s: i8) -> u64 {
    ft_at(0, y, m, d, h, mi, s)
}

/// Wednesday 2026-12-09 15:30:00 UTC.
fn ctx() -> DateContext {
    DateContext::fixed(ft(2026, 12, 9, 15, 30, 0), 0)
}

fn date(text: &str) -> Option<(u64, u64)> {
    parse_date(text, &ctx()).map(|s| (s.lo, s.hi))
}

/// `[start, end)` as an inclusive span.
fn period(start: u64, end: u64) -> Option<(u64, u64)> {
    Some((start, end - 1))
}

#[test]
fn date_constants_and_names() {
    // DATE-001, DATE-002, DATE-003
    let now = ft(2026, 12, 9, 15, 30, 0);
    assert_eq!(
        date("today"),
        period(ft(2026, 12, 9, 0, 0, 0), ft(2026, 12, 10, 0, 0, 0))
    );
    assert_eq!(
        date("Yesterday"),
        period(ft(2026, 12, 8, 0, 0, 0), ft(2026, 12, 9, 0, 0, 0))
    );
    assert_eq!(
        date("tomorrow"),
        period(ft(2026, 12, 10, 0, 0, 0), ft(2026, 12, 11, 0, 0, 0))
    );
    assert_eq!(date("now"), Some((now, now)));
    assert_eq!(date("mtd"), Some((ft(2026, 12, 1, 0, 0, 0), now)));
    assert_eq!(date("qtd"), Some((ft(2026, 10, 1, 0, 0, 0), now)));
    assert_eq!(date("ytd"), Some((ft(2026, 1, 1, 0, 0, 0), now)));
    assert_eq!(
        date("march"),
        period(ft(2026, 3, 1, 0, 0, 0), ft(2026, 4, 1, 0, 0, 0))
    );
    assert_eq!(date("dec"), date("december"));
    assert_eq!(date("wednesday"), date("today"), "today counts");
    assert_eq!(
        date("mon"),
        period(ft(2026, 12, 7, 0, 0, 0), ft(2026, 12, 8, 0, 0, 0))
    );
    assert_eq!(
        date("thursday"),
        period(ft(2026, 12, 3, 0, 0, 0), ft(2026, 12, 4, 0, 0, 0))
    );
}

#[test]
fn relative_dates() {
    // DATE-004, DATE-005
    let now = ft(2026, 12, 9, 15, 30, 0);
    assert_eq!(
        date("thisweek"),
        period(ft(2026, 12, 7, 0, 0, 0), ft(2026, 12, 14, 0, 0, 0))
    );
    assert_eq!(
        date("current-month"),
        period(ft(2026, 12, 1, 0, 0, 0), ft(2027, 1, 1, 0, 0, 0))
    );
    assert_eq!(
        date("lastweek"),
        period(ft(2026, 11, 30, 0, 0, 0), ft(2026, 12, 7, 0, 0, 0))
    );
    assert_eq!(
        date("last2weeks"),
        period(ft(2026, 11, 23, 0, 0, 0), ft(2026, 12, 7, 0, 0, 0))
    );
    assert_eq!(
        date("prevmonth"),
        period(ft(2026, 11, 1, 0, 0, 0), ft(2026, 12, 1, 0, 0, 0))
    );
    assert_eq!(
        date("previous-2-years"),
        period(ft(2024, 1, 1, 0, 0, 0), ft(2026, 1, 1, 0, 0, 0))
    );
    assert_eq!(
        date("nextmonth"),
        period(ft(2027, 1, 1, 0, 0, 0), ft(2027, 2, 1, 0, 0, 0))
    );
    assert_eq!(
        date("coming3days"),
        period(ft(2026, 12, 10, 0, 0, 0), ft(2026, 12, 13, 0, 0, 0))
    );
    assert_eq!(date("pastweek"), Some((ft(2026, 12, 2, 15, 30, 0), now)));
    assert_eq!(date("past3days"), Some((ft(2026, 12, 6, 15, 30, 0), now)));
    assert_eq!(date("7days"), date("past7days"));
    assert_eq!(
        date("in-the-last-2-hours"),
        Some((ft(2026, 12, 9, 13, 30, 0), now))
    );
    assert_eq!(date("pastmonth"), Some((ft(2026, 11, 9, 15, 30, 0), now)));
    assert_eq!(date("2hrs"), Some((ft(2026, 12, 9, 13, 30, 0), now)));
    assert_eq!(date("days"), None);
    assert_eq!(date("this2weeks"), None);
    let sunday = DateContext::fixed(ft(2026, 12, 9, 15, 30, 0), 0).with_first_day_of_week(6);
    assert_eq!(
        parse_date("thisweek", &sunday).map(|s| s.lo),
        Some(ft(2026, 12, 6, 0, 0, 0))
    );
}

#[test]
fn absolute_dates() {
    // DATE-006 to DATE-012, DATE-014
    let year = period(ft(2024, 1, 1, 0, 0, 0), ft(2025, 1, 1, 0, 0, 0));
    assert_eq!(date("2024"), year);
    assert_eq!(date("24"), year);
    assert_eq!(
        date("2024-05"),
        period(ft(2024, 5, 1, 0, 0, 0), ft(2024, 6, 1, 0, 0, 0))
    );
    assert_eq!(date("05/2024"), date("2024-05"));
    assert_eq!(date("2024/05"), date("2024-05"));
    let day = period(ft(2024, 5, 6, 0, 0, 0), ft(2024, 5, 7, 0, 0, 0));
    assert_eq!(date("2024-05-06"), day);
    assert_eq!(date("2024/5/6"), day);
    assert_eq!(date("20240506"), day);
    assert_eq!(date("240506"), day);
    assert_eq!(date("06/05/2024"), day, "day-month-year by default");
    assert_eq!(date("6.5.2024"), day);
    assert_eq!(date("06/05/24"), day);
    let us = ctx().with_date_order(DateOrder::MonthDayYear);
    assert_eq!(parse_date("05/06/2024", &us).map(|s| (s.lo, s.hi)), day);
    assert_eq!(
        date("2024-05-06T10:30"),
        period(ft(2024, 5, 6, 10, 30, 0), ft(2024, 5, 6, 10, 31, 0))
    );
    assert_eq!(
        date("2024-05-06 10"),
        period(ft(2024, 5, 6, 10, 0, 0), ft(2024, 5, 6, 11, 0, 0))
    );
    assert_eq!(
        date("20240506T103015"),
        period(ft(2024, 5, 6, 10, 30, 15), ft(2024, 5, 6, 10, 30, 16))
    );
    let ms = ft(2024, 5, 6, 10, 30, 15) + 5_000_000;
    assert_eq!(date("2024-05-06T10:30:15.5"), Some((ms, ms + 999_999)));
    // Excel serial 45418 = 2024-05-06.
    assert_eq!(date("45418"), day);
    assert_eq!(
        date("133595856000000000"),
        Some((133_595_856_000_000_000, 133_595_856_000_000_000))
    );
    assert_eq!(date("0x10"), Some((16, 16)));
    for bad in [
        "2024-13",
        "2024-02-30",
        "2024-05-06T25:00",
        "1/2/3/4",
        "abc",
        "123",
        "2024-05T10",
        "0000",
    ] {
        assert_eq!(date(bad), None, "{bad}");
    }
    assert_eq!(
        date("2024-02-29"),
        period(ft(2024, 2, 29, 0, 0, 0), ft(2024, 3, 1, 0, 0, 0))
    );
}

#[test]
fn dates_in_a_time_zone() {
    // Local midnight in UTC+1 is 23:00 UTC the day before.
    let berlin = DateContext::fixed(ft(2026, 12, 9, 15, 30, 0), 3600);
    let s = parse_date("today", &berlin).expect("valid");
    assert_eq!(
        (s.lo, s.hi),
        (
            ft_at(1, 2026, 12, 9, 0, 0, 0),
            ft_at(1, 2026, 12, 10, 0, 0, 0) - 1
        )
    );
    assert_eq!(s.lo, ft(2026, 12, 8, 23, 0, 0));
    // Just after local midnight it is already the next day.
    let late = DateContext::fixed(ft(2026, 12, 9, 23, 30, 0), 3600);
    assert_eq!(
        parse_date("today", &late).map(|s| s.lo),
        Some(ft(2026, 12, 9, 23, 0, 0))
    );
}

#[test]
fn date_comparisons() {
    // DATE-013
    let d = |text| {
        parse_values(text, |v| parse_date(v, &ctx()), Bounds::Period).map(|s| s.ranges().to_vec())
    };
    let y2024 = ft(2024, 1, 1, 0, 0, 0);
    let y2025 = ft(2025, 1, 1, 0, 0, 0);
    assert_eq!(d(">2024"), Some(vec![(y2025, MAX_KNOWN)]));
    assert_eq!(d(">=2024"), Some(vec![(y2024, MAX_KNOWN)]));
    assert_eq!(d("<2024"), Some(vec![(0, y2024 - 1)]));
    assert_eq!(d("<=2024"), Some(vec![(0, y2025 - 1)]));
    assert_eq!(
        d("2023..2024"),
        Some(vec![(ft(2023, 1, 1, 0, 0, 0), y2025 - 1)])
    );
    assert_eq!(d("2023-2024"), d("2023..2024"));
    assert_eq!(
        d("2024-01..2024-03"),
        Some(vec![(y2024, ft(2024, 4, 1, 0, 0, 0) - 1)])
    );
    assert_eq!(
        d("today;yesterday"),
        Some(vec![(
            ft(2026, 12, 8, 0, 0, 0),
            ft(2026, 12, 10, 0, 0, 0) - 1
        )])
    );
}

// ----- date parts, wildcard dates, durations, metric sizes (M3.1c) ------------

const S: u64 = 10_000_000;
const MIN: u64 = 60 * S;
const HR: u64 = 60 * MIN;
const D: u64 = 24 * HR;

fn part(text: &str, p: DatePart) -> Vec<(u64, u64)> {
    ranges(&parse_part(text, p, &ctx()))
}

fn day_number(y: i16, m: i8, d: i8) -> u64 {
    let since = jiff::civil::date(y, m, d).duration_since(jiff::civil::date(1601, 1, 1));
    u64::try_from(since.as_secs() / 86_400).expect("after 1601")
}

#[test]
fn date_part_values() {
    // DATE-015, D-044
    use DatePart::*;
    assert_eq!(part("2024", Year), [(2024, 2024)]);
    assert_eq!(part("2000..2010", Year), [(2000, 2010)]);
    assert_eq!(part(">2020", Year), [(2021, MAX_KNOWN)]);
    assert_eq!(part("december", Month), [(12, 12)]);
    assert_eq!(part("dec;1", Month), [(1, 1), (12, 12)]);
    assert!(parse_part("13", Month, &ctx()).is_none());
    assert_eq!(part("25th", Day), [(25, 25)]);
    assert_eq!(part("1st", Day), [(1, 1)]);
    assert!(parse_part("32", Day, &ctx()).is_none());
    assert!(parse_part("th", Day, &ctx()).is_none());
    assert_eq!(part("monday..friday", DayOfWeek), [(1, 5)]);
    assert_eq!(part("sun", DayOfWeek), [(0, 0)]);
    assert_eq!(part("6", DayOfWeek), [(6, 6)]);
    assert!(parse_part("7", DayOfWeek, &ctx()).is_none());
    assert_eq!(part(">12", Hour), [(13, MAX_KNOWN)]);
    assert_eq!(part("12am", Hour), [(0, 0)]);
    assert_eq!(part("12pm", Hour), [(12, 12)]);
    assert_eq!(part("2pm", Hour), [(14, 14)]);
    assert!(parse_part("13pm", Hour, &ctx()).is_none());
    assert_eq!(
        part("17:30", Time),
        [(17 * HR + 30 * MIN, 17 * HR + 31 * MIN - 1)]
    );
    // A time range ends at its end time (M3.2c, as Everything).
    assert_eq!(part("10am..2pm", Time), [(10 * HR, 14 * HR)]);
    assert_eq!(part("9am", Time), [(9 * HR, 10 * HR - 1)]);
    assert_eq!(
        part("2:30pm", Time),
        [(14 * HR + 30 * MIN, 14 * HR + 31 * MIN - 1)]
    );
    assert_eq!(
        part("17:30:15.5", Time),
        [(
            17 * HR + 30 * MIN + 155 * S / 10,
            17 * HR + 30 * MIN + 156 * S / 10 - 1
        )]
    );
    assert!(parse_part("24:00", Time, &ctx()).is_none());
    let dec9 = day_number(2026, 12, 9);
    assert_eq!(part("2026-12-09", Date), [(dec9, dec9)]);
    assert_eq!(part("today", Date), [(dec9, dec9)]);
    assert_eq!(
        part("2026", Date),
        [(day_number(2026, 1, 1), day_number(2026, 12, 31))]
    );
    assert_eq!(part(">=yesterday", Date), [(dec9 - 1, MAX_KNOWN)]);
}

#[test]
fn date_parts_of_a_filetime() {
    use DatePart::*;
    let utc = TimeZone::UTC;
    let t = ft(2026, 12, 9, 15, 30, 7);
    assert_eq!(part_of(&utc, t, Year), 2026);
    assert_eq!(part_of(&utc, t, Month), 12);
    assert_eq!(part_of(&utc, t, Day), 9);
    assert_eq!(part_of(&utc, t, DayOfWeek), 3);
    assert_eq!(part_of(&utc, t, Hour), 15);
    assert_eq!(part_of(&utc, t, Time), 15 * HR + 30 * MIN + 7 * S);
    assert_eq!(part_of(&utc, t, Date), day_number(2026, 12, 9));
    // One hour west of UTC it is still 8 December, 23:00, a Tuesday.
    let west = TimeZone::fixed(Offset::constant(-1));
    let t = ft(2026, 12, 9, 0, 0, 0);
    assert_eq!(part_of(&west, t, Day), 8);
    assert_eq!(part_of(&west, t, Hour), 23);
    assert_eq!(part_of(&west, t, DayOfWeek), 2);
    assert_eq!(part_of(&utc, UNKNOWN, Year), UNKNOWN);
    assert_eq!(part_of(&utc, MAX_KNOWN, Year), UNKNOWN);
    assert_eq!(part_of(&utc, 0, Date), 0);
}

#[test]
fn wildcard_dates() {
    // DATE-008
    use DatePart::*;
    let w = |s: &str| {
        wildcard_date(s).map(|v| {
            v.into_iter()
                .map(|(p, s)| (p, s.lo, s.hi))
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(
        w("2024-*-25"),
        Some(vec![(Year, 2024, 2024), (Day, 25, 25)])
    );
    assert_eq!(
        w("*-12-25T10"),
        Some(vec![(Month, 12, 12), (Day, 25, 25), (Hour, 10, 10)])
    );
    assert_eq!(
        w("2024-*-* 10:30"),
        Some(vec![
            (Year, 2024, 2024),
            (Time, 10 * HR + 30 * MIN, 10 * HR + 31 * MIN - 1)
        ])
    );
    assert_eq!(w("*-*-*t*:*:*"), Some(vec![]));
    assert_eq!(w("*"), Some(vec![]));
    assert_eq!(w("2024-12-25"), None);
    assert_eq!(w("2024-*-25T*:30"), None);
    assert_eq!(w("2024-13-*"), None);
    assert_eq!(w("*-*-*-*"), None);
    assert_eq!(w("2024-*T10"), None);
}

fn dur(text: &str) -> Vec<(u64, u64)> {
    ranges(&parse_duration(text))
}

#[test]
fn durations() {
    // DATE-016 to DATE-019, D-044
    assert_eq!(dur("1h30m"), [(90 * MIN, 91 * MIN - 1)]);
    assert_eq!(dur("90s"), [(90 * S, 91 * S - 1)]);
    assert_eq!(dur("2min"), [(2 * MIN, 3 * MIN - 1)]);
    assert_eq!(dur("1day"), [(D, 2 * D - 1)]);
    assert_eq!(dur("1d2hours"), [(26 * HR, 27 * HR - 1)]);
    assert_eq!(dur("3:20"), [(200 * S, 201 * S - 1)]);
    assert_eq!(
        dur("1:02:03.5"),
        [(3723 * S + S / 2, 3723 * S + 6 * S / 10 - 1)]
    );
    assert_eq!(dur("2:00:00:00"), [(2 * D, 2 * D + S - 1)]);
    assert_eq!(dur("PT1H30M"), [(90 * MIN, 91 * MIN - 1)]);
    assert_eq!(dur("P2W"), [(14 * D, 21 * D - 1)]);
    assert_eq!(dur("P1DT2H"), [(26 * HR, 27 * HR - 1)]);
    let alt = 365 * D + 60 * D + 3 * D + 4 * HR + 5 * MIN + 6 * S;
    assert_eq!(dur("P0001-02-03T04:05:06"), [(alt, alt + S - 1)]);
    assert_eq!(dur("P00010203T040506"), [(alt, alt + S - 1)]);
    assert_eq!(dur("short"), [(MIN, 5 * MIN - 1)]);
    assert_eq!(dur("very-short;very-long"), [(0, MIN - 1), (HR, MAX_KNOWN)]);
    assert_eq!(dur(">5m"), [(6 * MIN, MAX_KNOWN)]);
    assert_eq!(dur("1m..2m"), [(MIN, 3 * MIN - 1)]);
    for bad in ["1m1h", "abc", "PT", "P1H", "1x", "1:2:3:4:5", "P1Y2"] {
        assert!(parse_duration(bad).is_none(), "{bad:?}");
    }
}

#[test]
fn metric_sizes() {
    // SIZE-003, MOD-026, D-044
    let m = |t: &str| parse_size_with(t, true).map(|s| (s.lo, s.hi));
    assert_eq!(m("1kb"), Some((1000, 1999)));
    assert_eq!(m("1.5k"), Some((1500, 1599)));
    assert_eq!(m("2mb"), Some((2_000_000, 2_999_999)));
    assert_eq!(m("1kib"), Some((1024, 2047)));
    assert_eq!(m("tiny"), Some((1, 10 * KB)));
    assert_eq!(m("65536"), Some((65536, 65536)));
}

#[test]
fn offset_table_agrees_with_the_zone() {
    // Central European rules: DST from the last Sunday of March, 02:00,
    // to the last Sunday of October, 03:00.
    let zone = TimeZone::posix("CET-1CEST,M3.5.0,M10.5.0/3").expect("valid rule");
    let table = LocalOffsets::new(&zone);
    let first = ft(1850, 1, 1, 0, 0, 0);
    let step = 37 * HR + 17 * MIN + 3 * S;
    // 1850 to about 2230: both ends of the table.
    for i in 0..90_000u64 {
        let t = first + i * step;
        for p in [DatePart::Hour, DatePart::Day, DatePart::Date] {
            assert_eq!(table.part(t, p), part_of(&zone, t, p), "{t} {p:?}");
        }
    }
    // Around a change: 2026-03-29 01:00 UTC is 03:00 summer time.
    let change = ft(2026, 3, 29, 1, 0, 0);
    assert_eq!(table.part(change - 1, DatePart::Hour), 1);
    assert_eq!(table.part(change, DatePart::Hour), 3);
    assert_eq!(table.part(UNKNOWN, DatePart::Hour), UNKNOWN);
}
