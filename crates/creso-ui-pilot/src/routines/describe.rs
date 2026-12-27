//! A routine's schedule in words, in the interface language.
//!
//! [`Schedule::describe`] stays English for the Remote Companion.

use creso_i18n::{Language, library_text};
use creso_pilot::routine::calendar::{CivilDate, Weekday, WeekdaySet};
use creso_pilot::routine::schedule::{Ends, RepeatUnit, Schedule, ordinal};
use creso_ui_shared::dates;
use jiff::civil::Date;

/// `Every weekday at 08:00` or `Every 2 months on the 31st at 9:00 AM, until March 5, 2027`.
pub(super) fn describe(schedule: &Schedule, twelve_hour: bool) -> String {
    let text = tr!(
        "routines.describe.at",
        repeat = repeat(schedule),
        time = schedule.time.label(twelve_hour)
    );
    match schedule.ends {
        Ends::Never => text,
        Ends::OnDate(end) => tr!(
            "routines.describe.until",
            text,
            date = date_label(end, dates::month_day_year)
        ),
        Ends::AfterRuns(1) => tr!("routines.describe.once", text),
        Ends::AfterRuns(runs) => tr!("routines.describe.times", text, runs),
    }
}

/// `Weekly on Monday`.
pub(super) fn weekly_on(day: Weekday) -> String {
    tr!("routines.describe.weekly", days = library_text(day.name()))
}

/// `Monthly on the 15th`.
pub(super) fn monthly_on(day: u8) -> String {
    tr!("routines.describe.monthly", day = day_of_month(day))
}

fn repeat(schedule: &Schedule) -> String {
    let every = schedule.every();
    match schedule.unit {
        RepeatUnit::Days if every == 1 => String::from(tr!("routines.describe.daily")),
        RepeatUnit::Days => tr!("routines.describe.every_days", every),
        RepeatUnit::Weeks => weeks(schedule.weekdays(), every),
        RepeatUnit::Months if every == 1 => monthly_on(schedule.month_day()),
        RepeatUnit::Months => tr!(
            "routines.describe.every_months",
            every,
            day = day_of_month(schedule.month_day())
        ),
        RepeatUnit::Years => {
            let date = date_label(schedule.start, dates::month_day);
            if every == 1 {
                tr!("routines.describe.yearly", date)
            } else {
                tr!("routines.describe.every_years", every, date)
            }
        }
    }
}

fn weeks(days: WeekdaySet, every: u32) -> String {
    if every == 1 && days == WeekdaySet::WORKDAYS {
        return String::from(tr!("routines.describe.every_weekday"));
    }
    if every == 1 && days == WeekdaySet::ALL {
        return String::from(tr!("routines.describe.daily"));
    }
    let name = if days.len() == 1 {
        Weekday::name
    } else {
        Weekday::short
    };
    let names: Vec<&str> = days.days().map(|day| library_text(name(day))).collect();
    let days = names.join(tr!("common.list_separator"));
    if every == 1 {
        tr!("routines.describe.weekly", days)
    } else {
        tr!("routines.describe.every_weeks", every, days)
    }
}

/// `15th` in English; other languages write the number.
fn day_of_month(day: u8) -> String {
    if Language::active() == Language::default() {
        ordinal(day)
    } else {
        day.to_string()
    }
}

/// `date` as a calendar date, or as `YYYY-MM-DD` when `jiff` does not know it.
pub(super) fn date_label(date: CivilDate, format: fn(Date) -> String) -> String {
    let known = || {
        let year = i16::try_from(date.year).ok()?;
        let (month, day) = (date.month.cast_signed(), date.day.cast_signed());
        Date::new(year, month, day).ok()
    };
    known().map_or_else(|| date.to_string(), format)
}

#[cfg(test)]
mod tests {
    use creso_pilot::routine::calendar::TimeOfDay;
    use creso_pilot::routine::schedule::QuickRepeat;

    use super::*;

    /// Every combination reads like the description the Remote Companion shows.
    #[test]
    fn english_matches_the_shared_description() -> Result<(), String> {
        let start = CivilDate::new(2026, 12, 13).ok_or("start")?;
        let end = CivilDate::new(2027, 3, 5).ok_or("end")?;
        let two_days = WeekdaySet::single(Weekday::Monday).toggled(Weekday::Thursday);
        let mut schedule = Schedule::quick(QuickRepeat::Daily, start, TimeOfDay::default());
        for unit in RepeatUnit::ALL {
            for every in [1, 3] {
                for weekdays in [
                    WeekdaySet::ALL,
                    WeekdaySet::WORKDAYS,
                    WeekdaySet::single(Weekday::Friday),
                    two_days,
                ] {
                    for ends in [
                        Ends::Never,
                        Ends::OnDate(end),
                        Ends::AfterRuns(1),
                        Ends::AfterRuns(4),
                    ] {
                        schedule.unit = unit;
                        schedule.every = every;
                        schedule.weekdays = weekdays;
                        schedule.ends = ends;
                        assert_eq!(describe(&schedule, true), schedule.describe(true));
                    }
                }
            }
        }
        Ok(())
    }
}
