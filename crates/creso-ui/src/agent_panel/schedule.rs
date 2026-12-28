//! Planned-message wall-clock helpers (typed hour/minute + arrow nudges).

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use creso_kit::Entity;
use creso_kit::component::input::InputState;
use jiff::{ToSpan, ZonedDateTime, civil::Time, tz::TimeZone};

/// Open composer schedule editor with hour/minute inputs.
#[derive(Clone)]
pub(crate) struct ScheduleTimePicker {
    pub(crate) hour_input: Entity<InputState>,
    pub(crate) minute_input: Entity<InputState>,
}

/// Parses a typed hour (`0`–`23`). Empty / partial input returns `None`.
#[must_use]
pub(crate) fn parse_hour(raw: &str) -> Option<u8> {
    parse_component(raw, 23)
}

/// Parses a typed minute (`0`–`59`). Empty / partial input returns `None`.
#[must_use]
pub(crate) fn parse_minute(raw: &str) -> Option<u8> {
    parse_component(raw, 59)
}

/// Wraps `value` by `delta` inside `0..=max` (hours or minutes).
#[must_use]
pub(crate) fn bump_component(value: u8, max: u8, delta: i8) -> u8 {
    let span = i16::from(max) + 1;
    let mut next = i16::from(value) + i16::from(delta);
    next %= span;
    if next < 0 {
        next += span;
    }
    u8::try_from(next).unwrap_or(0)
}

/// Formats `hour`/`minute` as a two-digit field (`"09"`).
#[must_use]
pub(crate) fn format_component(value: u8) -> String {
    format!("{value:02}")
}

/// Next local occurrence of `hour`:`minute` after `now` (today, else tomorrow).
#[must_use]
pub(crate) fn resolve_send_at(now: &ZonedDateTime, hour: u8, minute: u8) -> Option<SystemTime> {
    let hour = i8::try_from(hour).ok()?;
    let minute = i8::try_from(minute).ok()?;
    let today = now.start_of_day().ok()?;
    let time = Time::new(hour, minute, 0, 0).ok()?;
    let mut candidate = today.with().time(time).build().ok()?;
    if candidate <= *now {
        candidate = candidate.checked_add(1.days()).ok()?;
    }
    Some(system_time_from_zoned(&candidate))
}

/// Formats a scheduled instant for chips and queue rows (`Today 18:30`, `Tomorrow 09:00`).
#[must_use]
pub(crate) fn format_send_at(send_at: SystemTime, now: &ZonedDateTime) -> String {
    zoned_from_system_time(send_at).map_or_else(
        || String::from(tr!("agents.schedule.scheduled")),
        |when| format_schedule_label_relative(&when, now),
    )
}

/// Default picker values: one minute after `now`, wrapped across midnight.
#[must_use]
pub(crate) fn default_picker_components(now: &ZonedDateTime) -> (u8, u8) {
    let bumped = now.checked_add(1.minutes()).unwrap_or_else(|_| now.clone());
    (
        u8::try_from(bumped.hour()).unwrap_or(0),
        u8::try_from(bumped.minute()).unwrap_or(0),
    )
}

fn parse_component(raw: &str, max: u8) -> Option<u8> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if !trimmed.chars().all(|ch| ch.is_ascii_digit()) {
        return None;
    }
    let value = trimmed.parse::<u8>().ok()?;
    (value <= max).then_some(value)
}

fn format_schedule_label_relative(when: &ZonedDateTime, now: &ZonedDateTime) -> String {
    let time = format!("{:02}:{:02}", when.hour(), when.minute());
    let when_day = when.start_of_day().ok();
    let today = now.start_of_day().ok();
    let tomorrow = today
        .as_ref()
        .and_then(|day| day.checked_add(1.days()).ok());
    if when_day.as_ref() == today.as_ref() {
        tr!("agents.schedule.today", time)
    } else if when_day.as_ref() == tomorrow.as_ref() {
        tr!("agents.schedule.tomorrow", time)
    } else {
        format!(
            "{} {time}",
            creso_ui_shared::dates::weekday_day_month(when.date())
        )
    }
}

fn system_time_from_zoned(when: &ZonedDateTime) -> SystemTime {
    let timestamp = when.timestamp();
    let secs = timestamp.as_second();
    let nanos = timestamp.subsec_nanosecond();
    if secs >= 0 && nanos >= 0 {
        UNIX_EPOCH + Duration::new(secs.cast_unsigned(), nanos.cast_unsigned())
    } else {
        UNIX_EPOCH
    }
}

fn zoned_from_system_time(when: SystemTime) -> Option<ZonedDateTime> {
    let duration = when.duration_since(UNIX_EPOCH).ok()?;
    let secs = i64::try_from(duration.as_secs()).ok()?;
    let nanos = i32::try_from(duration.subsec_nanos()).ok()?;
    let ts = jiff::Timestamp::new(secs, nanos).ok()?;
    Some(ts.to_zoned_datetime(TimeZone::system()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    fn fixed_zoned(year: i16, month: i8, day: i8, hour: i8, minute: i8) -> Option<ZonedDateTime> {
        date(year, month, day)
            .at(hour, minute, 0, 0)
            .to_zoned_datetime(TimeZone::UTC)
            .ok()
    }

    #[test]
    fn parses_and_rejects_out_of_range_components() {
        assert_eq!(parse_hour("9"), Some(9));
        assert_eq!(parse_hour("23"), Some(23));
        assert_eq!(parse_hour("24"), None);
        assert_eq!(parse_minute("00"), Some(0));
        assert_eq!(parse_minute("59"), Some(59));
        assert_eq!(parse_minute("60"), None);
        assert_eq!(parse_hour(" 7 "), Some(7));
        assert_eq!(parse_hour(""), None);
        assert_eq!(parse_hour("1a"), None);
    }

    #[test]
    fn bumps_wrap_around_hour_and_minute() {
        assert_eq!(bump_component(23, 23, 1), 0);
        assert_eq!(bump_component(0, 23, -1), 23);
        assert_eq!(bump_component(59, 59, 1), 0);
        assert_eq!(bump_component(0, 59, -1), 59);
        assert_eq!(bump_component(10, 23, 1), 11);
    }

    #[test]
    fn resolve_send_at_picks_today_or_tomorrow() {
        let Some(now) = fixed_zoned(2026, 3, 10, 14, 0) else {
            return;
        };
        let Some(later_today) = resolve_send_at(&now, 18, 30) else {
            return;
        };
        let Some(tomorrow_morning) = resolve_send_at(&now, 9, 0) else {
            return;
        };
        assert!(later_today > system_time_from_zoned(&now));
        assert!(tomorrow_morning > later_today);

        let Some(later_zdt) = fixed_zoned(2026, 3, 10, 18, 30) else {
            return;
        };
        let Some(tomorrow_zdt) = fixed_zoned(2026, 3, 11, 9, 0) else {
            return;
        };
        assert_eq!(
            format_schedule_label_relative(&later_zdt, &now),
            "Today 18:30"
        );
        assert_eq!(
            format_schedule_label_relative(&tomorrow_zdt, &now),
            "Tomorrow 09:00"
        );
    }

    #[test]
    fn default_picker_components_are_one_minute_ahead() {
        let Some(now) = fixed_zoned(2026, 3, 10, 14, 59) else {
            return;
        };
        assert_eq!(default_picker_components(&now), (15, 0));
    }
}
