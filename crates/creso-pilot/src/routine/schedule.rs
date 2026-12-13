//! When a routine repeats: a simple repeat rule like the repeat picker of a to-do app
//! ("Repeat every N days | weeks | months | years"), never free cron text.

use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use super::calendar::{CivilDate, TimeOfDay, Weekday, WeekdaySet, days_in_month};

/// Longest repeat interval accepted by the form.
pub const MAX_EVERY: u32 = 999;

/// Unit of "Repeat every N …".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RepeatUnit {
    /// Every N days.
    #[default]
    Days,
    /// Every N weeks, on chosen weekdays.
    Weeks,
    /// Every N months, on a day of the month.
    Months,
    /// Every N years, on the start date's month and day.
    Years,
}

impl RepeatUnit {
    /// All units in form order.
    pub const ALL: [Self; 4] = [Self::Days, Self::Weeks, Self::Months, Self::Years];

    /// Plural label for the form (`days`).
    pub const fn label(self) -> &'static str {
        match self {
            Self::Days => "days",
            Self::Weeks => "weeks",
            Self::Months => "months",
            Self::Years => "years",
        }
    }
}

/// When a routine stops repeating.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "value")]
pub enum Ends {
    /// Repeats forever.
    #[default]
    Never,
    /// Last run on this date (inclusive).
    OnDate(CivilDate),
    /// Stops after this many scheduled runs.
    AfterRuns(u32),
}

/// Quick choices of the repeat picker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickRepeat {
    /// Every day.
    Daily,
    /// Monday to Friday.
    Weekdays,
    /// Once a week on one weekday.
    Weekly,
    /// Once a month on one day.
    Monthly,
    /// Anything else (the custom form).
    Custom,
}

/// A repeat rule in the computer's local time zone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Schedule {
    /// Repeat every `every` units (at least 1).
    pub every: u32,
    /// Unit of `every`.
    pub unit: RepeatUnit,
    /// Weekdays for [`RepeatUnit::Weeks`] (empty = the start date's weekday).
    #[serde(default)]
    pub weekdays: WeekdaySet,
    /// Day of the month for [`RepeatUnit::Months`] (0 = the start date's day). Months without
    /// that day run on their last day.
    #[serde(default)]
    pub month_day: u8,
    /// Time of day.
    pub time: TimeOfDay,
    /// First day the routine may run.
    pub start: CivilDate,
    /// When it stops.
    #[serde(default)]
    pub ends: Ends,
}

impl Schedule {
    /// The schedule of a quick choice, starting `today` at `time`. [`QuickRepeat::Custom`] starts
    /// as daily.
    pub fn quick(choice: QuickRepeat, today: CivilDate, time: TimeOfDay) -> Self {
        let mut schedule = Self {
            every: 1,
            unit: RepeatUnit::Days,
            weekdays: WeekdaySet::EMPTY,
            month_day: 0,
            time,
            start: today,
            ends: Ends::Never,
        };
        match choice {
            QuickRepeat::Daily | QuickRepeat::Custom => {}
            QuickRepeat::Weekdays => {
                schedule.unit = RepeatUnit::Weeks;
                schedule.weekdays = WeekdaySet::WORKDAYS;
            }
            QuickRepeat::Weekly => {
                schedule.unit = RepeatUnit::Weeks;
                schedule.weekdays = WeekdaySet::single(today.weekday());
            }
            QuickRepeat::Monthly => {
                schedule.unit = RepeatUnit::Months;
                schedule.month_day = today.day;
            }
        }
        schedule
    }

    /// Which quick choice this schedule is, or [`QuickRepeat::Custom`].
    pub fn quick_kind(&self) -> QuickRepeat {
        if self.every != 1 || self.ends != Ends::Never {
            return QuickRepeat::Custom;
        }
        match self.unit {
            RepeatUnit::Days => QuickRepeat::Daily,
            RepeatUnit::Weeks if self.weekdays() == WeekdaySet::WORKDAYS => QuickRepeat::Weekdays,
            RepeatUnit::Weeks if self.weekdays().len() == 1 => QuickRepeat::Weekly,
            RepeatUnit::Months => QuickRepeat::Monthly,
            RepeatUnit::Weeks | RepeatUnit::Years => QuickRepeat::Custom,
        }
    }

    /// Repeat interval, at least 1.
    pub fn every(&self) -> u32 {
        self.every.clamp(1, MAX_EVERY)
    }

    /// Weekdays a weekly schedule runs on (the start date's weekday when none is chosen).
    pub fn weekdays(&self) -> WeekdaySet {
        if self.weekdays.is_empty() {
            WeekdaySet::single(self.start.weekday())
        } else {
            self.weekdays
        }
    }

    /// Day of the month a monthly schedule runs on (1–31).
    pub fn month_day(&self) -> u8 {
        match self.month_day {
            0 => self.start.day,
            day => day.min(31),
        }
    }

    /// Why the schedule cannot be saved, if it cannot.
    pub fn problem(&self) -> Option<&'static str> {
        if self.every == 0 || self.every > MAX_EVERY {
            return Some("Repeat every 1 to 999.");
        }
        if self.month_day > 31 {
            return Some("Pick a day of the month from 1 to 31.");
        }
        match self.ends {
            Ends::OnDate(end) if end < self.start => Some("The end date is before the start."),
            Ends::AfterRuns(0) => Some("End after at least one run."),
            _ => None,
        }
    }

    /// The schedule in words, e.g. `Every weekday at 08:00` or
    /// `Every 2 months on the 31st at 9:00 AM, until March 5, 2027`.
    pub fn describe(&self, twelve_hour: bool) -> String {
        let every = self.every();
        let repeat = match self.unit {
            RepeatUnit::Days if every == 1 => String::from("Daily"),
            RepeatUnit::Days => format!("Every {every} days"),
            RepeatUnit::Weeks => self.describe_weeks(every),
            RepeatUnit::Months => {
                let day = ordinal(self.month_day());
                if every == 1 {
                    format!("Monthly on the {day}")
                } else {
                    format!("Every {every} months on the {day}")
                }
            }
            RepeatUnit::Years => {
                let day = self.start.month_day_label();
                if every == 1 {
                    format!("Yearly on {day}")
                } else {
                    format!("Every {every} years on {day}")
                }
            }
        };
        let mut text = format!("{repeat} at {}", self.time.label(twelve_hour));
        match self.ends {
            Ends::Never => {}
            Ends::OnDate(end) => {
                let _ = write!(text, ", until {}", end.long_label());
            }
            Ends::AfterRuns(1) => text.push_str(", once"),
            Ends::AfterRuns(runs) => {
                let _ = write!(text, ", {runs} times");
            }
        }
        text
    }

    fn describe_weeks(&self, every: u32) -> String {
        let days = self.weekdays();
        if every == 1 && days == WeekdaySet::WORKDAYS {
            return String::from("Every weekday");
        }
        if every == 1 && days == WeekdaySet::ALL {
            return String::from("Daily");
        }
        let names: Vec<&str> = if days.len() == 1 {
            days.days().map(Weekday::name).collect()
        } else {
            days.days().map(Weekday::short).collect()
        };
        let names = names.join(", ");
        if every == 1 {
            format!("Weekly on {names}")
        } else {
            format!("Every {every} weeks on {names}")
        }
    }

    /// The date a run of the month `year`-`month` falls on (the last day when the month is too
    /// short), for monthly schedules.
    pub fn monthly_date(&self, year: i32, month: u8) -> Option<CivilDate> {
        let day = self.month_day().min(days_in_month(year, month));
        CivilDate::new(year, month, day)
    }

    /// The date a run of `year` falls on (February 28 for a February 29 start in other years),
    /// for yearly schedules.
    pub fn yearly_date(&self, year: i32) -> Option<CivilDate> {
        let day = self.start.day.min(days_in_month(year, self.start.month));
        CivilDate::new(year, self.start.month, day)
    }
}

/// `1st`, `2nd`, `3rd`, `4th`, `11th`, `21st`, …
pub fn ordinal(day: u8) -> String {
    let suffix = match (day % 10, day % 100) {
        (_, 11..=13) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    };
    format!("{day}{suffix}")
}

#[cfg(test)]
mod tests;
