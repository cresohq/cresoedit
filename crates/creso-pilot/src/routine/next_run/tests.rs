use jiff::tz::TimeZone;
use proptest::prelude::*;

use super::{DuePlan, ON_TIME_GRACE_SECS, local_date, local_instant, next_run, plan_due};
use crate::routine::calendar::{CivilDate, TimeOfDay, Weekday, WeekdaySet, days_in_month};
use crate::routine::schedule::{Ends, QuickRepeat, RepeatUnit, Schedule};

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// Central Europe: clocks go forward at 02:00 on the last Sunday of March and back at 03:00 on
/// the last Sunday of October.
fn berlin() -> Result<TimeZone, jiff::Error> {
    TimeZone::posix("CET-1CEST,M3.5.0,M10.5.0/3")
}

/// US Eastern: forward on the second Sunday of March, back on the first Sunday of November.
fn new_york() -> Result<TimeZone, jiff::Error> {
    TimeZone::posix("EST5EDT,M3.2.0,M11.1.0")
}

fn date(year: i32, month: u8, day: u8) -> Result<CivilDate, String> {
    CivilDate::new(year, month, day).ok_or_else(|| format!("{year}-{month}-{day} is invalid"))
}

fn time(hour: u8, minute: u8) -> TimeOfDay {
    TimeOfDay { hour, minute }
}

fn at(tz: &TimeZone, day: CivilDate, hour: u8, minute: u8) -> Result<i64, String> {
    local_instant(day, time(hour, minute), tz).ok_or_else(|| String::from("no instant"))
}

/// Runs of `schedule` after `from`, at most `count`.
fn runs(schedule: &Schedule, tz: &TimeZone, from: i64, count: usize) -> Vec<i64> {
    let mut out = Vec::new();
    let mut after = from;
    while out.len() < count {
        let Some(next) = next_run(schedule, tz, after, 0) else {
            break;
        };
        out.push(next);
        after = next;
    }
    out
}

#[test]
fn the_first_run_is_today_when_the_time_is_still_ahead() -> TestResult {
    let tz = TimeZone::UTC;
    let today = date(2026, 12, 13)?;
    let schedule = Schedule::quick(QuickRepeat::Daily, today, time(8, 0));
    assert_eq!(
        next_run(&schedule, &tz, at(&tz, today, 7, 0)?, 0),
        Some(at(&tz, today, 8, 0)?)
    );
    // At 08:00 exactly the run is now, so the next one is tomorrow.
    assert_eq!(
        next_run(&schedule, &tz, at(&tz, today, 8, 0)?, 0),
        Some(at(&tz, today.add_days(1).ok_or("date")?, 8, 0)?)
    );
    Ok(())
}

#[test]
fn nothing_runs_before_the_start_date() -> TestResult {
    let tz = TimeZone::UTC;
    let schedule = Schedule::quick(QuickRepeat::Daily, date(2027, 1, 10)?, time(8, 0));
    let first = next_run(&schedule, &tz, at(&tz, date(2026, 12, 13)?, 12, 0)?, 0);
    assert_eq!(first, Some(at(&tz, date(2027, 1, 10)?, 8, 0)?));
    Ok(())
}

#[test]
fn weekdays_skip_the_weekend() -> TestResult {
    let tz = TimeZone::UTC;
    // Friday 2026-12-18 after the run: the next run is Monday.
    let schedule = Schedule::quick(QuickRepeat::Weekdays, date(2026, 12, 13)?, time(8, 0));
    let next = next_run(&schedule, &tz, at(&tz, date(2026, 12, 18)?, 9, 0)?, 0);
    assert_eq!(next, Some(at(&tz, date(2026, 12, 21)?, 8, 0)?));
    Ok(())
}

#[test]
fn every_second_week_counts_from_the_start_week() -> TestResult {
    let tz = TimeZone::UTC;
    let mut schedule = Schedule::quick(QuickRepeat::Weekly, date(2026, 12, 14)?, time(8, 0));
    schedule.every = 2;
    schedule.weekdays = WeekdaySet::single(Weekday::Monday).toggled(Weekday::Wednesday);
    let list = runs(&schedule, &tz, at(&tz, date(2026, 12, 13)?, 0, 0)?, 4);
    let expected = [
        date(2026, 12, 14)?,
        date(2026, 12, 16)?,
        date(2026, 12, 28)?,
        date(2026, 12, 30)?,
    ];
    let dates: Vec<_> = list.iter().filter_map(|t| local_date(*t, &tz)).collect();
    assert_eq!(dates, expected);
    Ok(())
}

#[test]
fn the_31st_runs_on_the_last_day_of_short_months() -> TestResult {
    let tz = TimeZone::UTC;
    let schedule = Schedule::quick(QuickRepeat::Monthly, date(2027, 1, 31)?, time(8, 0));
    let list = runs(&schedule, &tz, at(&tz, date(2027, 1, 1)?, 0, 0)?, 4);
    let dates: Vec<_> = list.iter().filter_map(|t| local_date(*t, &tz)).collect();
    let expected = [
        date(2027, 1, 31)?,
        date(2027, 2, 28)?,
        date(2027, 3, 31)?,
        date(2027, 4, 30)?,
    ];
    assert_eq!(dates, expected);
    Ok(())
}

#[test]
fn a_leap_day_runs_on_february_28_in_other_years() -> TestResult {
    let tz = TimeZone::UTC;
    let mut schedule = Schedule::quick(QuickRepeat::Daily, date(2028, 2, 29)?, time(8, 0));
    schedule.unit = RepeatUnit::Years;
    let list = runs(&schedule, &tz, at(&tz, date(2028, 1, 1)?, 0, 0)?, 2);
    let dates: Vec<_> = list.iter().filter_map(|t| local_date(*t, &tz)).collect();
    assert_eq!(dates, [date(2028, 2, 29)?, date(2029, 2, 28)?]);
    Ok(())
}

#[test]
fn a_time_in_the_spring_gap_runs_right_after_it() -> TestResult {
    let tz = berlin()?;
    // 2027-03-28 02:30 does not exist in Berlin; the run moves to 03:30.
    let day = date(2027, 3, 28)?;
    let schedule = Schedule::quick(QuickRepeat::Daily, date(2027, 3, 1)?, time(2, 30));
    let next = next_run(&schedule, &tz, at(&tz, date(2027, 3, 27)?, 12, 0)?, 0);
    assert_eq!(next, Some(at(&tz, day, 3, 30)?));
    assert_eq!(next.and_then(|t| local_date(t, &tz)), Some(day));
    Ok(())
}

#[test]
fn a_time_that_exists_twice_runs_once() -> TestResult {
    let tz = berlin()?;
    // 2027-10-31 02:30 happens twice in Berlin.
    let schedule = Schedule::quick(QuickRepeat::Daily, date(2027, 10, 1)?, time(2, 30));
    let list = runs(&schedule, &tz, at(&tz, date(2027, 10, 30)?, 12, 0)?, 2);
    let dates: Vec<_> = list.iter().filter_map(|t| local_date(*t, &tz)).collect();
    assert_eq!(dates, [date(2027, 10, 31)?, date(2027, 11, 1)?]);
    Ok(())
}

#[test]
fn ends_on_a_date_or_after_runs() -> TestResult {
    let tz = TimeZone::UTC;
    let mut schedule = Schedule::quick(QuickRepeat::Daily, date(2027, 1, 1)?, time(8, 0));
    schedule.ends = Ends::OnDate(date(2027, 1, 2)?);
    let list = runs(&schedule, &tz, at(&tz, date(2026, 12, 31)?, 0, 0)?, 5);
    assert_eq!(list.len(), 2);
    schedule.ends = Ends::AfterRuns(3);
    let from = at(&tz, date(2026, 12, 31)?, 0, 0)?;
    assert!(next_run(&schedule, &tz, from, 2).is_some());
    assert_eq!(next_run(&schedule, &tz, from, 3), None);
    Ok(())
}

#[test]
fn due_runs_are_planned() -> TestResult {
    let tz = TimeZone::UTC;
    let schedule = Schedule::quick(QuickRepeat::Daily, date(2027, 1, 1)?, time(8, 0));
    let since = at(&tz, date(2027, 1, 1)?, 0, 0)?;
    let eight = at(&tz, date(2027, 1, 1)?, 8, 0)?;
    assert_eq!(
        plan_due(&schedule, &tz, since, eight - 60, 0, true),
        DuePlan::Wait(Some(eight))
    );
    // A few minutes late is still on time, even without catching up.
    let late = eight + ON_TIME_GRACE_SECS - 1;
    let on_time = DuePlan::Run {
        due: eight,
        missed: 0,
    };
    assert_eq!(plan_due(&schedule, &tz, since, late, 0, false), on_time);
    Ok(())
}

#[test]
fn several_missed_runs_catch_up_once_or_are_skipped() -> TestResult {
    let tz = TimeZone::UTC;
    let schedule = Schedule::quick(QuickRepeat::Daily, date(2027, 1, 1)?, time(8, 0));
    let since = at(&tz, date(2027, 1, 1)?, 0, 0)?;
    // CresoEdit starts on January 4 at noon: runs of the 1st to the 4th were missed.
    let now = at(&tz, date(2027, 1, 4)?, 12, 0)?;
    let newest = at(&tz, date(2027, 1, 4)?, 8, 0)?;
    assert_eq!(
        plan_due(&schedule, &tz, since, now, 0, true),
        DuePlan::Run {
            due: newest,
            missed: 4
        }
    );
    assert_eq!(
        plan_due(&schedule, &tz, since, now, 0, false),
        DuePlan::SkipMissed {
            due: newest,
            missed: 4
        }
    );
    // Afterwards the routine waits for its next time.
    let tomorrow = at(&tz, date(2027, 1, 5)?, 8, 0)?;
    assert_eq!(
        plan_due(&schedule, &tz, newest, now, 1, true),
        DuePlan::Wait(Some(tomorrow))
    );
    Ok(())
}

fn zones() -> Vec<TimeZone> {
    [berlin(), new_york()]
        .into_iter()
        .flatten()
        .chain([TimeZone::UTC])
        .collect()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn the_next_run_is_never_in_the_past(
        zone in 0_usize..3,
        hour in 0_u8..24,
        minute in 0_u8..60,
        unit in 0_usize..4,
        every in 1_u32..5,
        start_offset in 0_i64..800,
        after_offset in -100_i64..1_500,
        seconds in 0_i64..86_400,
    ) {
        let zones = zones();
        let tz = zones.get(zone).cloned().unwrap_or(TimeZone::UTC);
        let base = CivilDate::new(2026, 1, 1).map_or(0, CivilDate::epoch_day);
        let start = CivilDate::from_epoch_day(base + start_offset);
        prop_assume!(start.is_some());
        let Some(start) = start else { return Ok(()) };
        let mut schedule = Schedule::quick(QuickRepeat::Daily, start, time(hour, minute));
        schedule.unit = RepeatUnit::ALL.get(unit).copied().unwrap_or_default();
        schedule.every = every;
        schedule.weekdays = WeekdaySet::single(Weekday::Tuesday).toggled(Weekday::Saturday);
        let after = (base + after_offset) * 86_400 + seconds;
        let next = next_run(&schedule, &tz, after, 0);
        prop_assert!(next.is_some());
        if let Some(next) = next {
            prop_assert!(next > after);
            let day = local_date(next, &tz);
            prop_assert!(day.is_some_and(|day| day >= start));
        }
    }

    #[test]
    fn daily_runs_never_skip_a_day_across_dst(
        zone in 0_usize..3,
        hour in 0_u8..24,
        minute in 0_u8..60,
        start_offset in 0_i64..365,
    ) {
        let zones = zones();
        let tz = zones.get(zone).cloned().unwrap_or(TimeZone::UTC);
        let base = CivilDate::new(2027, 1, 1).map_or(0, CivilDate::epoch_day);
        let Some(start) = CivilDate::from_epoch_day(base + start_offset) else {
            return Err(TestCaseError::fail("no start"));
        };
        let schedule = Schedule::quick(QuickRepeat::Daily, start, time(hour, minute));
        let from = (start.epoch_day() - 1) * 86_400;
        let list = runs(&schedule, &tz, from, 400);
        prop_assert_eq!(list.len(), 400);
        let days: Vec<i64> = list
            .iter()
            .filter_map(|t| local_date(*t, &tz))
            .map(CivilDate::epoch_day)
            .collect();
        prop_assert_eq!(days.first().copied(), Some(start.epoch_day()));
        for pair in days.windows(2) {
            prop_assert_eq!(pair.get(1).copied(), pair.first().map(|d| d + 1));
        }
    }

    #[test]
    fn monthly_runs_hit_every_month_once(day in 1_u8..32, start_month in 1_u8..13) {
        let tz = TimeZone::UTC;
        let start = CivilDate::new(2027, start_month, 1);
        prop_assume!(start.is_some());
        let Some(start) = start else { return Ok(()) };
        let mut schedule = Schedule::quick(QuickRepeat::Monthly, start, time(9, 0));
        schedule.month_day = day;
        let list = runs(&schedule, &tz, (start.epoch_day() - 1) * 86_400, 24);
        let dates: Vec<CivilDate> = list.iter().filter_map(|t| local_date(*t, &tz)).collect();
        prop_assert_eq!(dates.len(), 24);
        for (index, date) in dates.iter().enumerate() {
            let months = i64::from(start_month) - 1 + i64::try_from(index).unwrap_or(0);
            prop_assert_eq!(i64::from(date.month), months % 12 + 1);
            prop_assert_eq!(date.day, day.min(days_in_month(date.year, date.month)));
        }
    }

    #[test]
    fn catching_up_never_runs_more_than_once(
        missed_days in 0_i64..60,
        catch_up in any::<bool>(),
    ) {
        let tz = TimeZone::UTC;
        let start = CivilDate::new(2027, 1, 1);
        let Some(start) = start else { return Err(TestCaseError::fail("no start")) };
        let schedule = Schedule::quick(QuickRepeat::Daily, start, time(8, 0));
        let since = start.epoch_day() * 86_400;
        let now = since + missed_days * 86_400 + 12 * 3_600;
        let plan = plan_due(&schedule, &tz, since, now, 0, catch_up);
        let due = match plan {
            DuePlan::Run { due, .. } | DuePlan::SkipMissed { due, .. } => due,
            DuePlan::Wait(_) => return Err(TestCaseError::fail("nothing due")),
        };
        prop_assert!(due <= now);
        // Done up to `due`, nothing else is due until the next day.
        let after = plan_due(&schedule, &tz, due, now, 1, catch_up);
        prop_assert!(matches!(after, DuePlan::Wait(Some(next)) if next > now));
    }
}
