use super::{Ends, QuickRepeat, RepeatUnit, Schedule, ordinal};
use crate::routine::calendar::{CivilDate, TimeOfDay, Weekday, WeekdaySet};

const EIGHT: TimeOfDay = TimeOfDay { hour: 8, minute: 0 };

fn date(year: i32, month: u8, day: u8) -> Result<CivilDate, String> {
    CivilDate::new(year, month, day).ok_or_else(|| format!("{year}-{month}-{day} is invalid"))
}

#[test]
fn quick_choices_describe_themselves() -> Result<(), String> {
    // 2026-12-13 is a Sunday.
    let today = date(2026, 12, 13)?;
    let cases = [
        (QuickRepeat::Daily, "Daily at 08:00"),
        (QuickRepeat::Weekdays, "Every weekday at 08:00"),
        (QuickRepeat::Weekly, "Weekly on Sunday at 08:00"),
        (QuickRepeat::Monthly, "Monthly on the 13th at 08:00"),
    ];
    for (choice, text) in cases {
        let schedule = Schedule::quick(choice, today, EIGHT);
        assert_eq!(schedule.describe(false), text);
        assert_eq!(schedule.quick_kind(), choice);
    }
    let custom = Schedule::quick(QuickRepeat::Custom, today, EIGHT);
    assert_eq!(custom.quick_kind(), QuickRepeat::Daily);
    Ok(())
}

#[test]
fn custom_schedules_describe_every_part() -> Result<(), String> {
    let start = date(2026, 12, 13)?;
    let mut schedule = Schedule::quick(QuickRepeat::Daily, start, EIGHT);
    schedule.every = 3;
    assert_eq!(schedule.describe(false), "Every 3 days at 08:00");
    assert_eq!(schedule.quick_kind(), QuickRepeat::Custom);

    schedule.unit = RepeatUnit::Weeks;
    schedule.every = 2;
    schedule.weekdays = WeekdaySet::single(Weekday::Monday).toggled(Weekday::Thursday);
    assert_eq!(
        schedule.describe(true),
        "Every 2 weeks on Mon, Thu at 8:00 AM"
    );

    schedule.unit = RepeatUnit::Months;
    schedule.every = 1;
    schedule.month_day = 31;
    schedule.ends = Ends::OnDate(date(2027, 3, 5)?);
    assert_eq!(
        schedule.describe(false),
        "Monthly on the 31st at 08:00, until March 5, 2027"
    );

    schedule.unit = RepeatUnit::Years;
    schedule.ends = Ends::AfterRuns(4);
    assert_eq!(
        schedule.describe(false),
        "Yearly on December 13 at 08:00, 4 times"
    );
    schedule.ends = Ends::AfterRuns(1);
    assert!(schedule.describe(false).ends_with(", once"));
    Ok(())
}

#[test]
fn a_weekly_schedule_without_days_uses_the_start_weekday() -> Result<(), String> {
    let mut schedule = Schedule::quick(QuickRepeat::Weekly, date(2026, 12, 14)?, EIGHT);
    schedule.weekdays = WeekdaySet::EMPTY;
    assert_eq!(schedule.weekdays(), WeekdaySet::single(Weekday::Monday));
    schedule.weekdays = WeekdaySet::ALL;
    assert_eq!(schedule.describe(false), "Daily at 08:00");
    Ok(())
}

#[test]
fn month_end_days_fall_back_to_the_last_day() -> Result<(), String> {
    let mut schedule = Schedule::quick(QuickRepeat::Monthly, date(2027, 1, 31)?, EIGHT);
    assert_eq!(schedule.monthly_date(2027, 2), Some(date(2027, 2, 28)?));
    assert_eq!(schedule.monthly_date(2028, 2), Some(date(2028, 2, 29)?));
    assert_eq!(schedule.monthly_date(2027, 4), Some(date(2027, 4, 30)?));
    schedule.start = date(2028, 2, 29)?;
    assert_eq!(schedule.yearly_date(2029), Some(date(2029, 2, 28)?));
    assert_eq!(schedule.yearly_date(2032), Some(date(2032, 2, 29)?));
    Ok(())
}

#[test]
fn invalid_schedules_are_explained() -> Result<(), String> {
    let mut schedule = Schedule::quick(QuickRepeat::Daily, date(2026, 12, 13)?, EIGHT);
    assert_eq!(schedule.problem(), None);
    schedule.every = 0;
    assert!(schedule.problem().is_some());
    schedule.every = 1;
    schedule.ends = Ends::OnDate(date(2026, 12, 12)?);
    assert!(schedule.problem().is_some());
    schedule.ends = Ends::AfterRuns(0);
    assert!(schedule.problem().is_some());
    Ok(())
}

#[test]
fn ordinals() {
    let cases = [
        (1, "1st"),
        (2, "2nd"),
        (3, "3rd"),
        (4, "4th"),
        (11, "11th"),
        (12, "12th"),
        (13, "13th"),
        (21, "21st"),
        (22, "22nd"),
        (31, "31st"),
    ];
    for (day, text) in cases {
        assert_eq!(ordinal(day), text);
    }
}

#[test]
fn stored_schedules_round_trip() -> Result<(), Box<dyn std::error::Error>> {
    let mut schedule = Schedule::quick(QuickRepeat::Weekdays, date(2026, 12, 13)?, EIGHT);
    schedule.ends = Ends::AfterRuns(3);
    let json = serde_json::to_string(&schedule)?;
    assert_eq!(serde_json::from_str::<Schedule>(&json)?, schedule);
    Ok(())
}
