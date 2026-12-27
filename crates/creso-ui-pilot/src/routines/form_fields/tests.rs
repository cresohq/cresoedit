use creso_pilot::routine::calendar::{CivilDate, TimeOfDay, Weekday, WeekdaySet};
use creso_pilot::routine::schedule::{Ends, QuickRepeat, RepeatUnit, Schedule};

use super::{
    Conflict, CustomValues, EndsChoice, FormFields, build_schedule, conflict, quick_label,
    validate_text,
};

fn today() -> Result<CivilDate, String> {
    // A Sunday.
    CivilDate::new(2026, 12, 13).ok_or_else(|| String::from("date"))
}

fn fields(quick: QuickRepeat, schedule: &Schedule) -> FormFields<'_> {
    FormFields {
        quick,
        quick_schedule: schedule,
        hour: "8",
        minute: "30",
        every: "2",
        unit: RepeatUnit::Weeks,
        weekdays: WeekdaySet::single(Weekday::Monday).toggled(Weekday::Friday),
        month_day: "31",
        start: "2027-01-04",
        ends: EndsChoice::Never,
        end_date: "",
        end_runs: "",
    }
}

#[test]
fn quick_choices_keep_their_schedule_and_take_the_time() -> Result<(), String> {
    let base = Schedule::quick(QuickRepeat::Weekdays, today()?, TimeOfDay::default());
    let schedule = build_schedule(&fields(QuickRepeat::Weekdays, &base))?;
    assert_eq!(schedule.weekdays, WeekdaySet::WORKDAYS);
    assert_eq!(
        schedule.time,
        TimeOfDay {
            hour: 8,
            minute: 30
        }
    );
    Ok(())
}

#[test]
fn custom_fields_build_the_schedule() -> Result<(), String> {
    let base = Schedule::quick(QuickRepeat::Daily, today()?, TimeOfDay::default());
    let mut input = fields(QuickRepeat::Custom, &base);
    let schedule = build_schedule(&input)?;
    assert_eq!(schedule.every, 2);
    assert_eq!(schedule.unit, RepeatUnit::Weeks);
    assert_eq!(schedule.month_day, 0);
    assert_eq!(
        schedule.describe(false),
        "Every 2 weeks on Mon, Fri at 08:30"
    );

    input.unit = RepeatUnit::Months;
    input.ends = EndsChoice::AfterRuns;
    input.end_runs = "6";
    let schedule = build_schedule(&input)?;
    assert_eq!(schedule.month_day, 31);
    assert_eq!(schedule.weekdays, WeekdaySet::EMPTY);
    assert_eq!(schedule.ends, Ends::AfterRuns(6));

    input.ends = EndsChoice::OnDate;
    input.end_date = "2027-06-30";
    let end = CivilDate::new(2027, 6, 30).ok_or("date")?;
    assert_eq!(build_schedule(&input)?.ends, Ends::OnDate(end));
    Ok(())
}

#[test]
fn bad_values_are_explained() -> Result<(), String> {
    let base = Schedule::quick(QuickRepeat::Daily, today()?, TimeOfDay::default());
    let mut input = fields(QuickRepeat::Custom, &base);
    input.hour = "24";
    assert!(build_schedule(&input).is_err());
    input.hour = "7";
    input.every = "0";
    assert!(build_schedule(&input).is_err());
    input.every = "x";
    assert!(build_schedule(&input).is_err());
    input.every = "1";
    input.start = "next week";
    assert!(build_schedule(&input).is_err());
    input.start = "2027-01-04";
    input.ends = EndsChoice::OnDate;
    input.end_date = "2027-01-01";
    assert_eq!(
        build_schedule(&input),
        Err(String::from("The end date is before the start."))
    );
    assert!(validate_text(" ", "p").is_err());
    assert!(validate_text("n", " ").is_err());
    assert_eq!(
        validate_text(" n ", " p "),
        Ok((String::from("n"), String::from("p")))
    );
    Ok(())
}

#[test]
fn quick_labels_name_today_or_the_edited_day() -> Result<(), String> {
    let today = today()?;
    let daily = Schedule::quick(QuickRepeat::Daily, today, TimeOfDay::default());
    assert_eq!(
        quick_label(QuickRepeat::Weekly, &daily, today),
        "Weekly on Sunday"
    );
    assert_eq!(
        quick_label(QuickRepeat::Monthly, &daily, today),
        "Monthly on the 13th"
    );
    let mut tuesday = Schedule::quick(QuickRepeat::Weekly, today, TimeOfDay::default());
    tuesday.weekdays = WeekdaySet::single(Weekday::Tuesday);
    assert_eq!(
        quick_label(QuickRepeat::Weekly, &tuesday, today),
        "Weekly on Tuesday"
    );
    assert_eq!(quick_label(QuickRepeat::Custom, &daily, today), "Custom…");
    Ok(())
}

#[test]
fn custom_values_come_from_the_schedule() -> Result<(), String> {
    let mut schedule = Schedule::quick(QuickRepeat::Monthly, today()?, TimeOfDay::default());
    schedule.ends = Ends::AfterRuns(3);
    let values = CustomValues::from_schedule(&schedule);
    assert_eq!(values.month_day, "13");
    assert_eq!(values.start, "2026-12-13");
    assert_eq!(values.ends, EndsChoice::AfterRuns);
    assert_eq!(values.end_runs, "3");
    Ok(())
}

#[test]
fn an_edit_notices_what_happened_elsewhere() {
    assert_eq!(conflict(Some("a"), Some("a")), None);
    assert_eq!(conflict(Some("a"), Some("b")), Some(Conflict::Changed));
    assert_eq!(conflict(Some("a"), None), Some(Conflict::Deleted));
}
