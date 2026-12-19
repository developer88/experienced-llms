use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};

/// Simple calendar date (year, month 1..=12, day 1..=31) replacing `chrono::NaiveDate`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SimpleDate {
    pub year: i32,
    pub month: u32,
    pub day: u32,
}

impl SimpleDate {
    pub fn from_ymd(year: i32, month: u32, day: u32) -> Option<Self> {
        if !(1..=12).contains(&month) {
            return None;
        }
        let max_day = days_in_month(year, month);
        if !(1..=max_day).contains(&day) {
            return None;
        }
        Some(Self { year, month, day })
    }

    pub fn format_ymd(&self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }

    /// Parses a leading `YYYY-MM-DD` prefix from RFC3339, SQLite `CURRENT_TIMESTAMP`, or bare date strings.
    pub fn parse_prefix(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        if trimmed.len() < 10 {
            return None;
        }
        let bytes = trimmed.as_bytes();
        if bytes[4] != b'-' || bytes[7] != b'-' {
            return None;
        }
        let year = trimmed[0..4].parse::<i32>().ok()?;
        let month = trimmed[5..7].parse::<u32>().ok()?;
        let day = trimmed[8..10].parse::<u32>().ok()?;
        Self::from_ymd(year, month, day)
    }
}

impl fmt::Display for SimpleDate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0)
}

fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap_year(year) => 29,
        2 => 28,
        _ => 0,
    }
}

/// Howard Hinnant's `civil_from_days`: converts days since Unix epoch (1970-01-01) to UTC `(year, month, day)`.
fn civil_from_days(days: i64) -> SimpleDate {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097) as u64; // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365; // [0, 399]
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let d = doy - (153 * mp + 2) / 5 + 1; // [1, 31]
    let m = if mp < 10 { mp + 3 } else { mp - 9 }; // [1, 12]
    let year = (y + i64::from(m <= 2)) as i32;
    SimpleDate {
        year,
        month: m as u32,
        day: d as u32,
    }
}

fn unix_secs_to_parts(unix_secs: i64) -> (SimpleDate, u32, u32, u32) {
    let days = unix_secs.div_euclid(86_400);
    let secs_of_day = unix_secs.rem_euclid(86_400) as u32;
    let hour = secs_of_day / 3600;
    let minute = (secs_of_day % 3600) / 60;
    let second = secs_of_day % 60;
    (civil_from_days(days), hour, minute, second)
}

/// Howard Hinnant's `days_from_civil`: converts UTC `(year, month, day)` to days since Unix epoch.
fn days_from_civil(year: i32, month: u32, day: u32) -> i64 {
    let y = i64::from(year) - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400) as u64;
    let m = u64::from(month);
    let d = u64::from(day);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + (doe as i64) - 719_468
}

/// Parses an RFC3339 UTC (`YYYY-MM-DDTHH:MM:SSZ`) or SQLite UTC (`YYYY-MM-DD HH:MM:SS`) timestamp to Unix seconds.
pub fn parse_datetime_to_unix_utc(raw: &str) -> Option<i64> {
    let trimmed = raw.trim();
    let date = SimpleDate::parse_prefix(trimmed)?;
    if trimmed.len() < 19 {
        return Some(days_from_civil(date.year, date.month, date.day) * 86_400);
    }
    let sep = trimmed.as_bytes()[10];
    if sep != b'T' && sep != b' ' && sep != b't' {
        return None;
    }
    if trimmed.as_bytes()[13] != b':' || trimmed.as_bytes()[16] != b':' {
        return None;
    }
    let hour = trimmed[11..13].parse::<i64>().ok()?;
    let minute = trimmed[14..16].parse::<i64>().ok()?;
    let second = trimmed[17..19].parse::<i64>().ok()?;
    if !(0..24).contains(&hour) || !(0..60).contains(&minute) || !(0..60).contains(&second) {
        return None;
    }
    let days = days_from_civil(date.year, date.month, date.day);
    Some(days * 86_400 + hour * 3600 + minute * 60 + second)
}

/// Current Unix timestamp in seconds.
pub fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Current UTC date.
pub fn today_utc() -> SimpleDate {
    civil_from_days(now_unix_secs().div_euclid(86_400))
}

/// UTC date offset by `delta_days` relative to today (e.g. `-1` for yesterday).
pub fn today_utc_offset_days(delta_days: i64) -> SimpleDate {
    let today_days = now_unix_secs().div_euclid(86_400);
    civil_from_days(today_days + delta_days)
}

/// Formats an arbitrary Unix timestamp (seconds) as UTC RFC3339 (`YYYY-MM-DDTHH:MM:SSZ`).
pub fn format_rfc3339_utc(unix_secs: i64) -> String {
    let (date, h, m, s) = unix_secs_to_parts(unix_secs);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        date.year, date.month, date.day, h, m, s
    )
}

/// Current UTC timestamp as RFC3339 (`YYYY-MM-DDTHH:MM:SSZ`).
pub fn now_rfc3339_utc() -> String {
    format_rfc3339_utc(now_unix_secs())
}

/// Current UTC timestamp in SQLite format (`YYYY-MM-DD HH:MM:SS`).
pub fn now_sqlite_utc() -> String {
    let (date, h, m, s) = unix_secs_to_parts(now_unix_secs());
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        date.year, date.month, date.day, h, m, s
    )
}

/// Compact backup timestamp with milliseconds (`YYYYMMDD_HHMMSS_mmm`).
pub fn backup_timestamp_utc() -> String {
    let dur = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let (date, h, m, s) = unix_secs_to_parts(dur.as_secs() as i64);
    let ms = dur.subsec_millis();
    format!(
        "{:04}{:02}{:02}_{:02}{:02}{:02}_{:03}",
        date.year, date.month, date.day, h, m, s, ms
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_epoch_and_leap_year_dates() {
        assert_eq!(
            civil_from_days(0),
            SimpleDate::from_ymd(1970, 1, 1).unwrap()
        );
        assert_eq!(format_rfc3339_utc(0), "1970-01-01T00:00:00Z");
        // 2024-02-29 (leap day)
        assert_eq!(
            civil_from_days(19_782),
            SimpleDate::from_ymd(2024, 2, 29).unwrap()
        );
        assert!(SimpleDate::from_ymd(2024, 2, 29).is_some());
        assert!(SimpleDate::from_ymd(2025, 2, 29).is_none());
    }

    #[test]
    fn test_parse_prefix_formats() {
        let expected = SimpleDate::from_ymd(2026, 10, 26).unwrap();
        assert_eq!(
            SimpleDate::parse_prefix("2026-10-26T12:00:00+00:00"),
            Some(expected)
        );
        assert_eq!(
            SimpleDate::parse_prefix("2026-10-26 12:00:00"),
            Some(expected)
        );
        assert_eq!(SimpleDate::parse_prefix("2026-10-26"), Some(expected));
        assert_eq!(SimpleDate::parse_prefix(""), None);
    }

    #[test]
    fn test_parse_datetime_to_unix_utc() {
        assert_eq!(parse_datetime_to_unix_utc("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(
            parse_datetime_to_unix_utc("1970-01-01 01:02:03"),
            Some(3723)
        );
        assert_eq!(
            parse_datetime_to_unix_utc("2024-02-29T00:00:00Z"),
            Some(19_782 * 86_400)
        );
        assert_eq!(parse_datetime_to_unix_utc("not-a-date"), None);
    }
}
