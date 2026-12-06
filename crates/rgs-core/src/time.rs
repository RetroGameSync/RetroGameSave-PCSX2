// SPDX-License-Identifier: AGPL-3.0-or-later
//! Minimal UTC timestamp formatting (avoids a date/time dependency).

/// Formats Unix seconds as `YYYY-MM-DDTHH:MM:SSZ` (proleptic Gregorian, UTC).
pub fn format_utc(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // Civil-from-days (H. Hinnant's public-domain algorithm description), reimplemented.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

/// Unix seconds from a civil date/time in UTC (inverse of [`format_utc`]); `None` if out of range.
pub fn unix_from_civil(y: i64, m: u32, d: u32, hh: u32, mm: u32, ss: u32) -> Option<i64> {
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) || hh > 23 || mm > 59 || ss > 60 {
        return None;
    }
    // Days-from-civil, same algorithm family as above, reimplemented.
    let (y, m, d) = (if m <= 2 { y - 1 } else { y }, m as i64, d as i64);
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400 + hh as i64 * 3600 + mm as i64 * 60 + ss as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_round_trip() {
        assert_eq!(unix_from_civil(1970, 1, 1, 0, 0, 0), Some(0));
        assert_eq!(unix_from_civil(2000, 2, 29, 0, 0, 0), Some(951_782_400));
        assert_eq!(unix_from_civil(2027, 1, 1, 0, 0, 0), Some(1_798_761_600));
        assert_eq!(unix_from_civil(1969, 12, 31, 23, 59, 59), Some(-1));
        assert_eq!(unix_from_civil(2026, 13, 1, 0, 0, 0), None);
        for t in [0i64, 86_399, 951_782_400, 1_798_761_600 + 12_345, 4_102_444_800] {
            let s = format_utc(t);
            let p = |a: usize, b: usize| s[a..b].parse::<u32>().unwrap();
            assert_eq!(unix_from_civil(s[0..4].parse().unwrap(), p(5, 7), p(8, 10), p(11, 13), p(14, 16), p(17, 19)), Some(t));
        }
    }

    #[test]
    fn known_values() {
        assert_eq!(format_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(format_utc(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(format_utc(1_798_761_600), "2027-01-01T00:00:00Z");
        assert_eq!(format_utc(-1), "1969-12-31T23:59:59Z");
    }
}
