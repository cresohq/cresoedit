//! A routine schedule as an agent writes it through CresoEdit's MCP server: a quick choice or a
//! custom repeat rule in plain words, never the stored bit fields.
//!
//! ```json
//! { "repeat": "weekdays", "time": "08:00" }
//! { "repeat": "custom", "every": 2, "unit": "weeks", "weekdays": ["mon", "thu"],
//!   "time": "09:30", "start": "2027-01-04", "ends": { "after_runs": 10 } }
//! ```

use serde_json::Value;

use super::calendar::{CivilDate, TimeOfDay, Weekday, WeekdaySet};
use super::schedule::{Ends, QuickRepeat, RepeatUnit, Schedule};

/// The schedule an agent described, starting `today` unless it names a `start` date.
///
/// # Errors
///
/// Returns a message for the agent when a field is missing, malformed, or out of range.
pub fn parse_schedule(value: &Value, today: CivilDate) -> Result<Schedule, String> {
    if !value.is_object() {
        return Err(String::from(
            "`schedule` must be an object such as {\"repeat\": \"daily\", \"time\": \"08:00\"}.",
        ));
    }
    let text = |key: &str| value.get(key).and_then(Value::as_str).map(str::trim);
    let time = parse_time(text("time").ok_or("`schedule.time` (HH:MM) is required.")?)?;
    let start = text("start").map_or(Ok(today), parse_date)?;
    let repeat = text("repeat").unwrap_or("daily");
    let quick = match repeat {
        "daily" => QuickRepeat::Daily,
        "weekdays" => QuickRepeat::Weekdays,
        "weekly" => QuickRepeat::Weekly,
        "monthly" => QuickRepeat::Monthly,
        "custom" => QuickRepeat::Custom,
        other => {
            return Err(format!(
                "Unknown `schedule.repeat` `{other}`: use daily, weekdays, weekly, monthly, or custom."
            ));
        }
    };
    let mut schedule = Schedule::quick(quick, start, time);
    if quick == QuickRepeat::Custom {
        schedule.every = value
            .get("every")
            .map_or(Some(1), Value::as_u64)
            .and_then(|every| u32::try_from(every).ok())
            .ok_or("`schedule.every` must be a whole number.")?;
        schedule.unit = match text("unit").unwrap_or("days") {
            "days" => RepeatUnit::Days,
            "weeks" => RepeatUnit::Weeks,
            "months" => RepeatUnit::Months,
            "years" => RepeatUnit::Years,
            other => {
                return Err(format!(
                    "Unknown `schedule.unit` `{other}`: use days, weeks, months, or years."
                ));
            }
        };
    }
    if let Some(days) = value.get("weekdays") {
        schedule.weekdays = parse_weekdays(days)?;
    }
    if let Some(day) = value.get("month_day") {
        schedule.month_day = day
            .as_u64()
            .and_then(|day| u8::try_from(day).ok())
            .ok_or("`schedule.month_day` must be a day from 1 to 31.")?;
    }
    if let Some(ends) = value.get("ends") {
        schedule.ends = parse_ends(ends)?;
    }
    schedule.problem().map_or(Ok(schedule), |problem| {
        Err(format!("Invalid schedule: {problem}"))
    })
}

fn parse_time(text: &str) -> Result<TimeOfDay, String> {
    let invalid = || format!("`{text}` is not a time of day (HH:MM, 24-hour clock).");
    let (hour, minute) = text.split_once(':').ok_or_else(invalid)?;
    let hour = hour.parse().map_err(|_| invalid())?;
    let minute = minute.parse().map_err(|_| invalid())?;
    TimeOfDay::new(hour, minute).ok_or_else(invalid)
}

fn parse_date(text: &str) -> Result<CivilDate, String> {
    let invalid = || format!("`{text}` is not a date (YYYY-MM-DD).");
    let mut parts = text.split('-');
    let (Some(year), Some(month), Some(day), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(invalid());
    };
    let year = year.parse().map_err(|_| invalid())?;
    let month = month.parse().map_err(|_| invalid())?;
    let day = day.parse().map_err(|_| invalid())?;
    CivilDate::new(year, month, day).ok_or_else(invalid)
}

fn parse_weekdays(value: &Value) -> Result<WeekdaySet, String> {
    let items = value
        .as_array()
        .ok_or("`schedule.weekdays` must be a list such as [\"mon\", \"thu\"].")?;
    let mut set = WeekdaySet::EMPTY;
    for item in items {
        let name = item
            .as_str()
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        let day = Weekday::ALL
            .into_iter()
            .find(|day| {
                let full = day.name().to_ascii_lowercase();
                !name.is_empty() && full.starts_with(&name) && name.len() >= 2
            })
            .ok_or_else(|| format!("Unknown weekday `{name}`."))?;
        if !set.contains(day) {
            set = set.toggled(day);
        }
    }
    Ok(set)
}

fn parse_ends(value: &Value) -> Result<Ends, String> {
    if value.as_str() == Some("never") {
        return Ok(Ends::Never);
    }
    if let Some(date) = value.get("on").and_then(Value::as_str) {
        return parse_date(date).map(Ends::OnDate);
    }
    if let Some(runs) = value.get("after_runs") {
        return runs
            .as_u64()
            .and_then(|runs| u32::try_from(runs).ok())
            .map(Ends::AfterRuns)
            .ok_or_else(|| String::from("`schedule.ends.after_runs` must be a whole number."));
    }
    Err(String::from(
        "`schedule.ends` must be \"never\", {\"on\": \"YYYY-MM-DD\"}, or {\"after_runs\": N}.",
    ))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::parse_schedule;
    use crate::routine::calendar::{CivilDate, Weekday, WeekdaySet};
    use crate::routine::schedule::{Ends, RepeatUnit};

    fn today() -> Result<CivilDate, String> {
        CivilDate::new(2026, 12, 21).ok_or_else(|| String::from("date"))
    }

    #[test]
    fn quick_choices_and_custom_rules_parse() -> Result<(), String> {
        let weekdays = parse_schedule(&json!({"repeat": "weekdays", "time": "08:00"}), today()?)?;
        assert_eq!(weekdays.describe(false), "Every weekday at 08:00");

        let custom = parse_schedule(
            &json!({
                "repeat": "custom", "every": 2, "unit": "weeks",
                "weekdays": ["mon", "thursday"], "time": "9:30",
                "start": "2027-01-04", "ends": {"after_runs": 10}
            }),
            today()?,
        )?;
        assert_eq!(custom.every, 2);
        assert_eq!(custom.unit, RepeatUnit::Weeks);
        assert_eq!(
            custom.weekdays,
            WeekdaySet::single(Weekday::Monday).toggled(Weekday::Thursday)
        );
        assert_eq!(custom.ends, Ends::AfterRuns(10));
        assert_eq!(custom.start, CivilDate::new(2027, 1, 4).ok_or("date")?);
        Ok(())
    }

    #[test]
    fn malformed_schedules_are_refused() -> Result<(), String> {
        for bad in [
            json!("daily"),
            json!({"repeat": "daily"}),
            json!({"repeat": "hourly", "time": "08:00"}),
            json!({"time": "25:00"}),
            json!({"time": "08:00", "start": "2027-02-30"}),
            json!({"repeat": "custom", "every": 0, "time": "08:00"}),
            json!({"time": "08:00", "weekdays": ["funday"]}),
            json!({"time": "08:00", "ends": {"after_runs": 0}}),
            json!({"time": "08:00", "ends": {"on": "2020-01-01"}}),
        ] {
            assert!(parse_schedule(&bad, today()?).is_err(), "{bad}");
        }
        Ok(())
    }
}
