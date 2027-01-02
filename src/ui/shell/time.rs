//! Local-time parsing and formatting helpers for UI timestamps.

// ---------------------------------------------------------------------------
// Local-time formatting of `last_used_at` (US-101, home view "上次连接")
// ---------------------------------------------------------------------------

/// Returns the local UTC offset in seconds (e.g. `28800` for UTC+8), or `0`
/// when the platform cannot provide it.
pub fn local_offset_secs() -> i64 {
    #[cfg(target_os = "windows")]
    {
        time::UtcOffset::current_local_offset()
            .map(|offset| i64::from(offset.whole_seconds()))
            .unwrap_or(0)
    }
    #[cfg(not(target_os = "windows"))]
    {
        0
    }
}

/// Parses the fixed RFC 3339 UTC form written by
/// [`crate::config::format_rfc3339`] (`YYYY-MM-DDTHH:MM:SSZ`) into Unix
/// seconds. Any other shape returns `None`.
pub fn parse_rfc3339_utc(value: &str) -> Option<i64> {
    let bytes = value.as_bytes();
    if bytes.len() != 20
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || bytes[10] != b'T'
        || bytes[13] != b':'
        || bytes[16] != b':'
        || bytes[19] != b'Z'
    {
        return None;
    }
    let num = |range: std::ops::Range<usize>| -> Option<i64> {
        let text = value.get(range)?;
        if !text.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        text.parse::<i64>().ok()
    };
    let year = num(0..4)?;
    let month = num(5..7)?;
    let day = num(8..10)?;
    let hour = num(11..13)?;
    let minute = num(14..16)?;
    let second = num(17..19)?;
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 59
    {
        return None;
    }
    let days = days_from_civil(year, month as u32, day as u32);
    Some(days * 86_400 + hour * 3_600 + minute * 60 + second)
}

/// Days since 1970-01-01 for a proleptic Gregorian date (Howard Hinnant's
/// `days_from_civil`, inverse of `config::civil_from_days`).
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = year - i64::from(month <= 2);
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400; // [0, 399]
    let m = i64::from(month);
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + i64::from(day) - 1; // [0, 365]
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy; // [0, 146096]
    era * 146_097 + doe - 719_468
}

/// Converts days since 1970-01-01 to (year, month, day).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { year + 1 } else { year };
    (year, month as u32, day as u32)
}

/// Formats Unix seconds as local `YYYY-MM-DD HH:MM` using `offset_secs`
/// (seconds east of UTC).
pub fn format_local_minute(unix_secs: i64, offset_secs: i64) -> String {
    let local = unix_secs + offset_secs;
    let days = local.div_euclid(86_400);
    let secs = local.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    let hour = secs / 3_600;
    let minute = (secs % 3_600) / 60;
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}")
}

/// Formats Unix seconds as local `HH:MM:SS` using `offset_secs` (seconds east
/// of UTC) for the log console.
pub fn format_local_clock(unix_secs: u64, offset_secs: i64) -> String {
    let local = unix_secs as i64 + offset_secs;
    let secs = local.rem_euclid(86_400);
    format!(
        "{:02}:{:02}:{:02}",
        secs / 3_600,
        (secs % 3_600) / 60,
        secs % 60
    )
}

/// Formats Unix seconds as local `YYYY-MM-DD HH:MM:SS` using `offset_secs`
/// (seconds east of UTC) for the crash error page.
pub fn format_local_datetime(unix_secs: u64, offset_secs: i64) -> String {
    let local = unix_secs as i64 + offset_secs;
    let days = local.div_euclid(86_400);
    let secs = local.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    let hour = secs / 3_600;
    let minute = (secs % 3_600) / 60;
    let second = secs % 60;
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}")
}

/// Text shown in the home connection list: the stored UTC timestamp rendered
/// in local time as `YYYY-MM-DD HH:MM`, or `从未连接` when absent/unreadable.
pub fn format_last_used(last_used_at: Option<&str>, offset_secs: i64) -> String {
    match last_used_at.and_then(parse_rfc3339_utc) {
        Some(unix_secs) => format_local_minute(unix_secs, offset_secs),
        None => "从未连接".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // -- time formatting ---------------------------------------------------

    #[test]
    fn rfc3339_parser_accepts_the_store_format_only() {
        assert_eq!(parse_rfc3339_utc("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(
            parse_rfc3339_utc("2023-11-14T22:13:20Z"),
            Some(1_700_000_000)
        );
        assert_eq!(
            parse_rfc3339_utc("2024-02-29T00:00:00Z"),
            Some(1_709_164_800)
        );
        for bad in [
            "",
            "2023-11-14 22:13:20",
            "2023-11-14T22:13:20+08:00",
            "2023-13-01T00:00:00Z",
            "2023-11-14T24:00:00Z",
            "2023-11-14T22:13:20",
            "abcd-ef-ghTij:kl:mnZ",
        ] {
            assert_eq!(parse_rfc3339_utc(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn last_used_is_formatted_in_local_time() {
        // 2026-12-23 06:02 UTC -> 14:02 at UTC+8 (design 01-home: 2026-12-23 14:02).
        assert_eq!(
            format_last_used(Some("2026-12-23T06:02:00Z"), 8 * 3600),
            "2026-12-23 14:02"
        );
        // Crossing midnight forwards and backwards.
        assert_eq!(
            format_last_used(Some("2023-11-14T22:13:20Z"), 8 * 3600),
            "2023-11-15 06:13"
        );
        assert_eq!(
            format_last_used(Some("2026-12-23T06:02:00Z"), -5 * 3600),
            "2026-12-23 01:02"
        );
        assert_eq!(
            format_last_used(Some("2026-01-01T00:30:00Z"), -3600),
            "2025-12-31 23:30"
        );
        // UTC.
        assert_eq!(
            format_last_used(Some("2026-12-20T09:15:00Z"), 0),
            "2026-12-20 09:15"
        );
    }

    #[test]
    fn missing_or_unreadable_last_used_shows_never_connected() {
        assert_eq!(format_last_used(None, 8 * 3600), "从未连接");
        assert_eq!(format_last_used(Some("garbage"), 8 * 3600), "从未连接");
        // Local offset helper always yields a sane offset (within ±14 h).
        let offset = local_offset_secs();
        assert!(offset.abs() <= 14 * 3600, "offset {offset}");
    }

    #[test]
    fn local_clock_formats_hh_mm_ss_with_offset() {
        assert_eq!(format_local_clock(0, 0), "00:00:00");
        assert_eq!(format_local_clock(3_661, 0), "01:01:01");
        assert_eq!(format_local_clock(0, 8 * 3_600), "08:00:00");
        assert_eq!(
            format_local_datetime(1_700_000_000, 8 * 3_600),
            "2023-11-15 06:13:20"
        );
        assert_eq!(format_local_datetime(0, 0), "1970-01-01 00:00:00");
        assert_eq!(format_local_clock(0, -5 * 3_600), "19:00:00");
    }
}
