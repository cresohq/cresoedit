//! Whether times are shown on a 12- or 24-hour clock, following the OS preference.

use std::sync::OnceLock;

use creso_core::ClockFormat;

use crate::dates;

/// `true` when `format` shows a 12-hour clock, asking the OS for [`ClockFormat::System`].
pub fn is_12_hour(format: ClockFormat) -> bool {
    match format {
        ClockFormat::System => uses_12_hour_clock(),
        ClockFormat::TwelveHour => true,
        ClockFormat::TwentyFourHour => false,
    }
}

/// `true` when the OS formats hours on a 12-hour clock with AM/PM.
///
/// Read once per process: on macOS from the user's locale and the
/// "24-hour time" setting, elsewhere a 24-hour clock is assumed.
fn uses_12_hour_clock() -> bool {
    static TWELVE_HOUR: OnceLock<bool> = OnceLock::new();
    *TWELVE_HOUR.get_or_init(|| os_hour_pattern().is_some_and(|p| pattern_is_12_hour(&p)))
}

/// Time of day of a Unix timestamp on the OS clock (`14:32` / `2:32 PM`); empty when invalid.
pub fn format_unix_time(secs: u64) -> String {
    let Ok(secs) = i64::try_from(secs) else {
        return String::new();
    };
    jiff::Timestamp::from_second(secs).map_or_else(
        |_| String::new(),
        |ts| {
            ts.to_zoned_datetime(jiff::tz::TimeZone::system())
                .strftime(time_of_day_pattern(is_12_hour(ClockFormat::System)))
                .to_string()
        },
    )
}

/// `jiff` strftime pattern for a time of day on the OS clock: `14:32` or `2:32 PM`.
const fn time_of_day_pattern(twelve_hour: bool) -> &'static str {
    if twelve_hour { "%-I:%M %p" } else { "%H:%M" }
}

#[cfg(target_os = "macos")]
fn os_hour_pattern() -> Option<String> {
    use objc2_foundation::{NSDateFormatter, NSLocale, NSString};

    let locale = NSLocale::autoupdatingCurrentLocale();
    NSDateFormatter::dateFormatFromTemplate_options_locale(
        &NSString::from_str("j"),
        0,
        Some(&locale),
    )
    .map(|pattern| pattern.to_string())
}

#[cfg(not(target_os = "macos"))]
const fn os_hour_pattern() -> Option<String> {
    None
}

/// Whether a Unicode date pattern (e.g. `h a`, `HH`) uses 12-hour hour fields.
/// Quoted literal text is ignored.
fn pattern_is_12_hour(pattern: &str) -> bool {
    let mut quoted = false;
    for ch in pattern.chars() {
        match ch {
            '\'' => quoted = !quoted,
            'h' | 'K' if !quoted => return true,
            _ => {}
        }
    }
    false
}

/// Formats the local date and time of a Unix timestamp.
///
/// For example, `Today 14:32`, `Yesterday 09:05`, `03 Dec 14:32` within the current year, or
/// `03 Dec 2025 14:32` before it. With `twelve_hour` the time reads `2:32 PM`.
pub fn day_and_time_label(secs: u64, now: &jiff::ZonedDateTime, twelve_hour: bool) -> String {
    let Some(at) = i64::try_from(secs)
        .ok()
        .and_then(|secs| jiff::Timestamp::from_second(secs).ok())
        .map(|ts| ts.to_zoned_datetime(now.time_zone().clone()))
    else {
        return String::new();
    };
    let time = at.strftime(time_of_day_pattern(twelve_hour));
    let day = at.date();
    let today = now.date();
    if day == today {
        tr!("shared.clock_format.today", time)
    } else if today.yesterday().is_ok_and(|yesterday| day == yesterday) {
        tr!("shared.clock_format.yesterday", time)
    } else if day.year() == today.year() {
        format!("{} {time}", dates::day_month(day))
    } else {
        format!("{} {time}", dates::day_month_year(day))
    }
}

/// Short label for when a chat message was sent: only the time of day for today
/// (`14:32` / `2:32 PM`), otherwise [`day_and_time_label`] (`Yesterday 09:05`, `03 Dec 14:32`).
pub fn message_time_label(secs: u64, now: &jiff::ZonedDateTime, twelve_hour: bool) -> String {
    let Some(at) = i64::try_from(secs)
        .ok()
        .and_then(|secs| jiff::Timestamp::from_second(secs).ok())
        .map(|ts| ts.to_zoned_datetime(now.time_zone().clone()))
    else {
        return String::new();
    };
    if at.date() == now.date() {
        at.strftime(time_of_day_pattern(twelve_hour)).to_string()
    } else {
        day_and_time_label(secs, now, twelve_hour)
    }
}

/// Shortest label for a list with little room: the time of day for today (`14:32`), otherwise the
/// day (`03 Dec`, or `03 Dec 2025` before the current year).
pub fn time_or_day_label(secs: u64, now: &jiff::ZonedDateTime, twelve_hour: bool) -> String {
    let Some(day) = i64::try_from(secs)
        .ok()
        .and_then(|secs| jiff::Timestamp::from_second(secs).ok())
        .map(|ts| ts.to_zoned_datetime(now.time_zone().clone()).date())
    else {
        return String::new();
    };
    if day == now.date() {
        message_time_label(secs, now, twelve_hour)
    } else if day.year() == now.year() {
        dates::day_month(day)
    } else {
        dates::day_month_year(day)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_12_hour_patterns_from_locale_templates() {
        assert!(pattern_is_12_hour("h a"));
        assert!(pattern_is_12_hour("a h"));
        assert!(pattern_is_12_hour("K a"));
        assert!(!pattern_is_12_hour("HH"));
        assert!(!pattern_is_12_hour("H 'h'"));
        assert!(!pattern_is_12_hour(""));
    }

    #[test]
    fn short_labels_show_the_time_today_and_the_day_before() -> Result<(), jiff::Error> {
        let at = |text: &str| {
            text.parse::<jiff::Timestamp>()
                .map(jiff::Timestamp::as_second)
        };
        let now = "2026-12-04T18:00:00Z"
            .parse::<jiff::Timestamp>()?
            .to_zoned_datetime(jiff::tz::TimeZone::UTC);
        for (text, label) in [
            ("2026-12-04T14:32:00Z", "14:32"),
            ("2026-12-03T23:59:00Z", "03 Dec"),
            ("2025-12-31T08:00:00Z", "31 Dec 2025"),
        ] {
            let secs = u64::try_from(at(text)?).unwrap_or_default();
            assert_eq!(time_or_day_label(secs, &now, false), label);
        }
        assert_eq!(time_or_day_label(u64::MAX, &now, false), "");
        Ok(())
    }

    #[test]
    fn os_clock_query_is_stable() {
        assert_eq!(uses_12_hour_clock(), uses_12_hour_clock());
    }

    #[test]
    fn explicit_formats_override_the_os() {
        assert!(is_12_hour(ClockFormat::TwelveHour));
        assert!(!is_12_hour(ClockFormat::TwentyFourHour));
        assert_eq!(is_12_hour(ClockFormat::System), uses_12_hour_clock());
    }

    #[test]
    fn message_time_shows_only_the_time_today() -> Result<(), jiff::Error> {
        let now =
            jiff::Timestamp::from_second(1_765_000_000)?.to_zoned_datetime(jiff::tz::TimeZone::UTC);
        let now_secs = 1_765_000_000_u64;
        assert_eq!(message_time_label(now_secs, &now, false), "05:46");
        assert_eq!(message_time_label(now_secs, &now, true), "5:46 AM");
        assert_eq!(
            message_time_label(now_secs - 86_400, &now, false),
            "Yesterday 05:46"
        );
        assert_eq!(
            message_time_label(now_secs - 10 * 86_400, &now, false),
            "26 Nov 05:46"
        );
        assert_eq!(message_time_label(u64::MAX, &now, false), "");
        Ok(())
    }

    #[test]
    fn time_pattern_matches_clock() {
        assert_eq!(time_of_day_pattern(false), "%H:%M");
        assert_eq!(time_of_day_pattern(true), "%-I:%M %p");
    }
}
