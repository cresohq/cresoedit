//! The next time a routine runs, and what to do when CresoEdit finds runs that are due.
//!
//! Schedules are wall-clock rules in a time zone. A time that does not exist on a day (it falls
//! into a daylight saving gap) runs at the first moment after the gap; a time that exists twice
//! runs at its first occurrence. So a due day is never skipped or run twice.

use jiff::Timestamp;
use jiff::civil;
use jiff::tz::TimeZone;

use super::calendar::{CivilDate, TimeOfDay};
use super::schedule::{Ends, RepeatUnit, Schedule};

/// A due time found this many seconds late (timer delayed, computer just woke up) still runs as
/// on time; older due times count as missed.
pub const ON_TIME_GRACE_SECS: i64 = 15 * 60;
/// Most repeat periods searched for the next date (every period has at least one date).
const MAX_PERIODS: i64 = 4_000;
/// Most missed times counted while catching up.
const MAX_MISSED: u32 = 100_000;

/// The instant `date` at `time` in `tz` (Unix seconds).
pub fn local_instant(date: CivilDate, time: TimeOfDay, tz: &TimeZone) -> Option<i64> {
    let date = civil::Date::new(
        i16::try_from(date.year).ok()?,
        i8::try_from(date.month).ok()?,
        i8::try_from(date.day).ok()?,
    )
    .ok()?;
    let at = date.at(
        i8::try_from(time.hour).ok()?,
        i8::try_from(time.minute).ok()?,
        0,
        0,
    );
    tz.to_ambiguous_zoned_datetime(at)
        .compatible()
        .ok()
        .map(|zoned| zoned.timestamp().as_second())
}

/// The calendar date of the instant `at` (Unix seconds) in `tz`.
pub fn local_date(at: i64, tz: &TimeZone) -> Option<CivilDate> {
    let date = Timestamp::from_second(at)
        .ok()?
        .to_zoned_datetime(tz.clone())
        .date();
    CivilDate::new(
        i32::from(date.year()),
        u8::try_from(date.month()).ok()?,
        u8::try_from(date.day()).ok()?,
    )
}

/// IANA name of this computer's time zone (`Europe/Berlin`), when the system tells it.
pub fn system_zone_name() -> Option<String> {
    TimeZone::system().iana_name().map(ToOwned::to_owned)
}

/// Seconds `tz` is ahead of UTC at the instant `at` (Unix seconds).
pub fn utc_offset_secs(at: i64, tz: &TimeZone) -> i32 {
    Timestamp::from_second(at).map_or(0, |at| tz.to_offset(at).seconds())
}

/// Seconds the computer's clock is ahead of UTC now.
#[must_use]
pub fn system_utc_offset_secs() -> i32 {
    utc_offset_secs(Timestamp::now().as_second(), &TimeZone::system())
}

/// The first run strictly after `after` (Unix seconds), or `None` when the routine has ended.
/// `runs_done` counts the scheduled runs so far (for "ends after N runs").
pub fn next_run(schedule: &Schedule, tz: &TimeZone, after: i64, runs_done: u32) -> Option<i64> {
    if let Ends::AfterRuns(limit) = schedule.ends
        && runs_done >= limit
    {
        return None;
    }
    // One day of margin: the local date of `after` may differ from the date a run is listed on.
    let from = local_date(after, tz)?.add_days(-1)?.max(schedule.start);
    for date in dates_from(schedule, from) {
        if let Ends::OnDate(end) = schedule.ends
            && date > end
        {
            return None;
        }
        if let Some(at) = local_instant(date, schedule.time, tz)
            && at > after
        {
            return Some(at);
        }
    }
    None
}

/// Dates the schedule runs on, from `from` (not before the start date) in increasing order.
fn dates_from(schedule: &Schedule, from: CivilDate) -> impl Iterator<Item = CivilDate> + '_ {
    let every = i64::from(schedule.every());
    let start = schedule.start;
    let first_period = match schedule.unit {
        RepeatUnit::Days => (from.epoch_day() - start.epoch_day()).div_euclid(every),
        RepeatUnit::Weeks => (week_start(from) - week_start(start)).div_euclid(7 * every),
        RepeatUnit::Months => (month_index(from) - month_index(start)).div_euclid(every),
        RepeatUnit::Years => (i64::from(from.year) - i64::from(start.year)).div_euclid(every),
    }
    .max(0);
    (first_period..first_period.saturating_add(MAX_PERIODS))
        .flat_map(move |period| period_dates(schedule, period.saturating_mul(every)))
        .filter(move |date| *date >= from && *date >= start)
}

/// The dates of the period `offset` units after the start's period.
fn period_dates(schedule: &Schedule, offset: i64) -> Vec<CivilDate> {
    let start = schedule.start;
    match schedule.unit {
        RepeatUnit::Days => start.add_days(offset).into_iter().collect(),
        RepeatUnit::Weeks => {
            let monday = week_start(start).saturating_add(offset.saturating_mul(7));
            schedule
                .weekdays()
                .days()
                .filter_map(|day| CivilDate::from_epoch_day(monday + i64::from(day.index())))
                .collect()
        }
        RepeatUnit::Months => {
            let index = month_index(start).saturating_add(offset);
            let year = i32::try_from(index.div_euclid(12)).ok();
            let month = u8::try_from(index.rem_euclid(12) + 1).ok();
            year.zip(month)
                .and_then(|(year, month)| schedule.monthly_date(year, month))
                .into_iter()
                .collect()
        }
        RepeatUnit::Years => i32::try_from(i64::from(start.year).saturating_add(offset))
            .ok()
            .and_then(|year| schedule.yearly_date(year))
            .into_iter()
            .collect(),
    }
}

/// Epoch day of the Monday of `date`'s week.
fn week_start(date: CivilDate) -> i64 {
    date.epoch_day() - i64::from(date.weekday().index())
}

/// Months since year 0 (`year * 12 + month - 1`).
fn month_index(date: CivilDate) -> i64 {
    i64::from(date.year) * 12 + i64::from(date.month) - 1
}

/// What to do with a routine at `now`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DuePlan {
    /// Nothing is due; the next run is at this time (`None` = the routine has ended).
    Wait(Option<i64>),
    /// Run once now. `due` is the newest due time (the routine is done up to it); `missed`
    /// counts the older due times this one run stands for.
    Run {
        /// Newest due time.
        due: i64,
        /// Due times that were missed.
        missed: u32,
    },
    /// The due times were missed and catching up is off: skip them, done up to `due`.
    SkipMissed {
        /// Newest due time.
        due: i64,
        /// Due times that were missed.
        missed: u32,
    },
}

/// Decides what happens at `now` to a routine that is done up to `since` (Unix seconds).
///
/// A due time found up to [`ON_TIME_GRACE_SECS`] late runs. Older due times are missed: with
/// `catch_up` the routine runs **once** for all of them, without it they are skipped. Either way
/// the routine then waits for its next time.
pub fn plan_due(
    schedule: &Schedule,
    tz: &TimeZone,
    since: i64,
    now: i64,
    runs_done: u32,
    catch_up: bool,
) -> DuePlan {
    let Some(first) = next_run(schedule, tz, since, runs_done) else {
        return DuePlan::Wait(None);
    };
    if first > now {
        return DuePlan::Wait(Some(first));
    }
    let mut latest = first;
    let mut count: u32 = 1;
    while count < MAX_MISSED {
        match next_run(schedule, tz, latest, runs_done) {
            Some(at) if at <= now => {
                latest = at;
                count += 1;
            }
            _ => break,
        }
    }
    if now.saturating_sub(latest) <= ON_TIME_GRACE_SECS {
        DuePlan::Run {
            due: latest,
            missed: count - 1,
        }
    } else if catch_up {
        DuePlan::Run {
            due: latest,
            missed: count,
        }
    } else {
        DuePlan::SkipMissed {
            due: latest,
            missed: count,
        }
    }
}

#[cfg(test)]
mod tests;
