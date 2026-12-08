//! EFU date values: a FILETIME number, or an ISO 8601 date.

/// 100 ns ticks per second.
const TICKS_PER_SECOND: i128 = 10_000_000;

/// Seconds from 1601-01-01 to 1970-01-01.
const FILETIME_UNIX_OFFSET: i128 = 11_644_473_600;

/// Parses a date cell. Returns `None` for an empty or unreadable value, which
/// the reader stores as unknown.
///
/// - All digits: a raw FILETIME (100 ns ticks since 1601-01-01 UTC), the form
///   Everything and es.exe write.
/// - Otherwise ISO 8601: `YYYY-MM-DD`, optionally followed by `T` (or a space)
///   and `hh:mm`, `hh:mm:ss` or `hh:mm:ss.fffffff`, and optionally `Z` or an
///   offset `+hh:mm`, `-hh:mm`, `+hhmm`. Without an offset the time is read as
///   UTC (PARITY D-020, to be checked against Everything in M3.2).
pub(crate) fn parse_date(cell: &[u8]) -> Option<u64> {
    let s = std::str::from_utf8(cell).ok()?.trim();
    if s.is_empty() {
        return None;
    }
    if s.bytes().all(|b| b.is_ascii_digit()) {
        return s.parse().ok();
    }
    parse_iso8601(s)
}

fn parse_iso8601(s: &str) -> Option<u64> {
    let b = s.as_bytes();
    let num = |from: usize, len: usize| -> Option<i64> {
        let part = b.get(from..from + len)?;
        if !part.iter().all(u8::is_ascii_digit) {
            return None;
        }
        std::str::from_utf8(part).ok()?.parse().ok()
    };
    let year = num(0, 4)?;
    if b.get(4) != Some(&b'-') || b.get(7) != Some(&b'-') {
        return None;
    }
    let month = num(5, 2)?;
    let day = num(8, 2)?;
    if !(1..=12).contains(&month) || day < 1 || day > days_in_month(year, month) {
        return None;
    }
    let mut pos = 10;
    let (mut hour, mut minute, mut second, mut ticks) = (0, 0, 0, 0i64);
    if matches!(b.get(pos), Some(b'T' | b't' | b' ')) {
        hour = num(pos + 1, 2)?;
        if b.get(pos + 3) != Some(&b':') {
            return None;
        }
        minute = num(pos + 4, 2)?;
        pos += 6;
        if b.get(pos) == Some(&b':') {
            second = num(pos + 1, 2)?;
            pos += 3;
            if matches!(b.get(pos), Some(b'.' | b',')) {
                pos += 1;
                let start = pos;
                while b.get(pos).is_some_and(u8::is_ascii_digit) {
                    pos += 1;
                }
                if pos == start {
                    return None;
                }
                // Keep 7 digits (100 ns), padding or truncating.
                let mut frac = 0i64;
                for k in 0..7 {
                    let d = if start + k < pos {
                        i64::from(b[start + k] - b'0')
                    } else {
                        0
                    };
                    frac = frac * 10 + d;
                }
                ticks = frac;
            }
        }
        if hour > 23 || minute > 59 || second > 60 {
            return None;
        }
    }
    let mut offset_minutes = 0i64;
    match b.get(pos) {
        None => {}
        Some(b'Z' | b'z') if pos + 1 == b.len() => {}
        Some(&sign @ (b'+' | b'-')) => {
            let oh = num(pos + 1, 2)?;
            let om = match (b.get(pos + 3), b.len() - pos) {
                (Some(b':'), 6) => num(pos + 4, 2)?,
                (_, 5) => num(pos + 3, 2)?,
                (None, 3) => 0,
                _ => return None,
            };
            offset_minutes = (oh * 60 + om) * if sign == b'-' { -1 } else { 1 };
        }
        _ => return None,
    }
    let days = days_from_civil(year, month, day);
    let seconds = i128::from(days) * 86_400
        + i128::from(hour * 3600 + minute * 60 + second - offset_minutes * 60);
    let filetime = (seconds + FILETIME_UNIX_OFFSET) * TICKS_PER_SECOND + i128::from(ticks);
    u64::try_from(filetime).ok()
}

fn is_leap(y: i64) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

fn days_in_month(y: i64, m: i64) -> i64 {
    match m {
        2 if is_leap(y) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Days since 1970-01-01 for a proleptic Gregorian date (H. Hinnant's
/// `days_from_civil`).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filetime_and_empty() {
        assert_eq!(
            parse_date(b"132537600000000000"),
            Some(132_537_600_000_000_000)
        );
        assert_eq!(parse_date(b" 0 "), Some(0));
        assert_eq!(parse_date(b""), None);
        assert_eq!(parse_date(b"   "), None);
        assert_eq!(parse_date(b"99999999999999999999999"), None);
    }

    #[test]
    fn iso8601_forms() {
        // 1970-01-01T00:00:00Z
        assert_eq!(parse_date(b"1970-01-01"), Some(116_444_736_000_000_000));
        // 2021-01-01T00:00:00Z.
        assert_eq!(
            parse_date(b"2021-01-01T00:00:00Z"),
            Some(132_539_328_000_000_000)
        );
        assert_eq!(
            parse_date(b"2021-01-01T00:00"),
            Some(132_539_328_000_000_000)
        );
        assert_eq!(
            parse_date(b"2021-01-01 01:00:00+01:00"),
            Some(132_539_328_000_000_000)
        );
        assert_eq!(
            parse_date(b"2020-12-31T23:00:00-0100"),
            Some(132_539_328_000_000_000)
        );
        assert_eq!(
            parse_date(b"2021-01-01T00:00:00.5Z"),
            Some(132_539_328_005_000_000)
        );
        assert_eq!(
            parse_date(b"2021-01-01T00:00:00.12345678"),
            Some(132_539_328_001_234_567)
        );
        assert_eq!(parse_date(b"1601-01-01T00:00:00Z"), Some(0));
        assert_eq!(
            parse_date(b"2024-02-29"),
            parse_date(b"2024-02-28").map(|t| t + 864_000_000_000)
        );
        assert_eq!(
            parse_date(b"2024-03-01"),
            parse_date(b"2024-02-29").map(|t| t + 864_000_000_000)
        );
    }

    #[test]
    fn invalid_iso8601() {
        for bad in [
            &b"2021-13-01"[..],
            b"2021-02-30",
            b"2023-02-29",
            b"2021-1-01",
            b"2021-01-01T25:00",
            b"2021-01-01T10",
            b"2021-01-01X",
            b"1600-12-31",
            b"yesterday",
        ] {
            assert_eq!(parse_date(bad), None, "{}", String::from_utf8_lossy(bad));
        }
    }
}
