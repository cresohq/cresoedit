use proptest::prelude::*;
use serde_json::json;

use super::{parse_schedule, schedule_value};
use crate::routine::calendar::{CivilDate, TimeOfDay, Weekday, WeekdaySet};
use crate::routine::schedule::{Ends, QuickRepeat, RepeatUnit, Schedule};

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
        json!({"repeat": "monthly", "month_day": 0, "time": "08:00"}),
        json!({"repeat": "monthly", "month_day": 32, "time": "08:00"}),
        json!({"time": "08:00", "ends": {"after_runs": 0}}),
        json!({"time": "08:00", "ends": {"on": "2020-01-01"}}),
    ] {
        assert!(parse_schedule(&bad, today()?).is_err(), "{bad}");
    }
    Ok(())
}

#[test]
fn a_schedule_is_written_with_the_values_that_apply() -> Result<(), String> {
    // December 21, 2026 is a Monday; the day comes from the start date.
    let mut schedule = Schedule::quick(QuickRepeat::Custom, today()?, TimeOfDay::default());
    schedule.unit = RepeatUnit::Weeks;
    schedule.every = 2;
    schedule.ends = Ends::AfterRuns(3);
    assert_eq!(
        schedule_value(&schedule),
        json!({
            "repeat": "custom", "every": 2, "unit": "weeks", "weekdays": ["mon"], "time": "09:00",
            "start": "2026-12-21", "ends": {"after_runs": 3}
        })
    );
    let monthly = Schedule::quick(QuickRepeat::Monthly, today()?, TimeOfDay::default());
    assert_eq!(
        schedule_value(&monthly),
        json!({
            "repeat": "monthly", "every": 1, "unit": "months", "month_day": 21, "time": "09:00",
            "start": "2026-12-21", "ends": "never"
        })
    );
    Ok(())
}

prop_compose! {
    fn any_schedule()(
        every in 1_u32..=999,
        unit in prop::sample::select(RepeatUnit::ALL.to_vec()),
        days in prop::collection::vec(0_u8..7, 0..7),
        month_day in 0_u8..=31,
        hour in 0_u8..24,
        minute in 0_u8..60,
        start in 0_i64..40_000,
        length in 0_i64..4_000,
        ends in 0_u8..3,
    ) -> Option<Schedule> {
        let start = CivilDate::from_epoch_day(start)?;
        let mut weekdays = WeekdaySet::EMPTY;
        for day in days {
            weekdays = weekdays.toggled(Weekday::from_index(day));
        }
        Some(Schedule {
            every,
            unit,
            weekdays,
            month_day,
            time: TimeOfDay::new(hour, minute)?,
            start,
            ends: match ends {
                0 => Ends::Never,
                1 => Ends::OnDate(start.add_days(length)?),
                _ => Ends::AfterRuns(u32::try_from(length).ok()? + 1),
            },
        })
    }
}

proptest! {
    /// Reading back what was written gives a schedule that runs at the same times.
    #[test]
    fn written_schedules_read_back(schedule in any_schedule()) {
        let schedule = schedule.ok_or_else(|| TestCaseError::reject("date"))?;
        let value = schedule_value(&schedule);
        let other_day = CivilDate::new(2030, 5, 5).ok_or_else(|| TestCaseError::reject("date"))?;
        let read = parse_schedule(&value, other_day).map_err(TestCaseError::fail)?;
        prop_assert_eq!(schedule_value(&read), value);
        prop_assert_eq!(read.describe(false), schedule.describe(false));
        prop_assert_eq!((read.start, read.time, read.ends), (schedule.start, schedule.time, schedule.ends));
        prop_assert_eq!(read.quick_kind(), schedule.quick_kind());
    }
}
