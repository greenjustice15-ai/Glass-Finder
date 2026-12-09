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
    assert!(t("!H").matches(Some(a)));
    assert!(!t("!H").matches(Some(h)));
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
