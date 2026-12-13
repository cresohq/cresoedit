//! The routine form without GPUI: quick choice labels, the values the custom fields start
//! with, and turning the typed values into a [`Schedule`].

use creso_pilot::routine::calendar::{CivilDate, TimeOfDay, WeekdaySet};
use creso_pilot::routine::schedule::{Ends, MAX_EVERY, QuickRepeat, RepeatUnit, Schedule, ordinal};

/// The quick choices in picker order.
pub(super) const QUICK_CHOICES: [QuickRepeat; 5] = [
    QuickRepeat::Daily,
    QuickRepeat::Weekdays,
    QuickRepeat::Weekly,
    QuickRepeat::Monthly,
    QuickRepeat::Custom,
];

/// How the routine ends, as picked in the form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum EndsChoice {
    Never,
    OnDate,
    AfterRuns,
}

impl EndsChoice {
    pub(super) const ALL: [Self; 3] = [Self::Never, Self::OnDate, Self::AfterRuns];

    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::Never => "Never",
            Self::OnDate => "On a date",
            Self::AfterRuns => "After N runs",
        }
    }
}

/// The typed values of the form.
#[derive(Debug)]
pub(super) struct FormFields<'a> {
    pub(super) quick: QuickRepeat,
    /// The schedule of the picked quick choice (or of the routine being edited).
    pub(super) quick_schedule: &'a Schedule,
    pub(super) hour: &'a str,
    pub(super) minute: &'a str,
    pub(super) every: &'a str,
    pub(super) unit: RepeatUnit,
    pub(super) weekdays: WeekdaySet,
    pub(super) month_day: &'a str,
    pub(super) start: &'a str,
    pub(super) ends: EndsChoice,
    pub(super) end_date: &'a str,
    pub(super) end_runs: &'a str,
}

/// Text the custom fields start with, taken from a schedule.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct CustomValues {
    pub(super) every: String,
    pub(super) month_day: String,
    pub(super) start: String,
    pub(super) ends: EndsChoice,
    pub(super) end_date: String,
    pub(super) end_runs: String,
}

impl CustomValues {
    pub(super) fn from_schedule(schedule: &Schedule) -> Self {
        let (ends, end_date, end_runs) = match schedule.ends {
            Ends::Never => (EndsChoice::Never, schedule.start, 10),
            Ends::OnDate(date) => (EndsChoice::OnDate, date, 10),
            Ends::AfterRuns(runs) => (EndsChoice::AfterRuns, schedule.start, runs),
        };
        Self {
            every: schedule.every().to_string(),
            month_day: schedule.month_day().to_string(),
            start: schedule.start.to_string(),
            ends,
            end_date: end_date.to_string(),
            end_runs: end_runs.to_string(),
        }
    }
}

/// Pill label of a quick choice. Weekly and monthly name the day of `current` when it is that
/// choice (an edited routine), else of `today`.
pub(super) fn quick_label(choice: QuickRepeat, current: &Schedule, today: CivilDate) -> String {
    let own = current.quick_kind() == choice;
    match choice {
        QuickRepeat::Daily => String::from("Daily"),
        QuickRepeat::Weekdays => String::from("Every weekday"),
        QuickRepeat::Weekly => {
            let day = if own {
                current
                    .weekdays()
                    .days()
                    .next()
                    .unwrap_or_else(|| today.weekday())
            } else {
                today.weekday()
            };
            format!("Weekly on {}", day.name())
        }
        QuickRepeat::Monthly => {
            let day = if own { current.month_day() } else { today.day };
            format!("Monthly on the {}", ordinal(day))
        }
        QuickRepeat::Custom => String::from("Custom…"),
    }
}

/// The schedule the typed values describe, or why they do not describe one.
pub(super) fn build_schedule(fields: &FormFields<'_>) -> Result<Schedule, String> {
    let time = parse_time(fields.hour, fields.minute)?;
    if fields.quick != QuickRepeat::Custom {
        let mut schedule = fields.quick_schedule.clone();
        schedule.time = time;
        return Ok(schedule);
    }
    let every = parse_number(fields.every)
        .filter(|every| (1..=MAX_EVERY).contains(every))
        .ok_or_else(|| format!("Repeat every 1 to {MAX_EVERY} {}.", fields.unit.label()))?;
    let start = CivilDate::parse(fields.start)
        .ok_or_else(|| String::from("Enter the start date as YYYY-MM-DD."))?;
    let month_day = if fields.unit == RepeatUnit::Months {
        parse_number(fields.month_day)
            .and_then(|day| u8::try_from(day).ok())
            .filter(|day| (1..=31).contains(day))
            .ok_or_else(|| String::from("Pick a day of the month from 1 to 31."))?
    } else {
        0
    };
    let ends = match fields.ends {
        EndsChoice::Never => Ends::Never,
        EndsChoice::OnDate => Ends::OnDate(
            CivilDate::parse(fields.end_date)
                .ok_or_else(|| String::from("Enter the end date as YYYY-MM-DD."))?,
        ),
        EndsChoice::AfterRuns => Ends::AfterRuns(
            parse_number(fields.end_runs)
                .filter(|runs| *runs >= 1)
                .ok_or_else(|| String::from("End after at least one run."))?,
        ),
    };
    let schedule = Schedule {
        every,
        unit: fields.unit,
        weekdays: if fields.unit == RepeatUnit::Weeks {
            fields.weekdays
        } else {
            WeekdaySet::EMPTY
        },
        month_day,
        time,
        start,
        ends,
    };
    if let Some(problem) = schedule.problem() {
        return Err(problem.to_owned());
    }
    Ok(schedule)
}

fn parse_number(text: &str) -> Option<u32> {
    let text = text.trim();
    if text.is_empty() || !text.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

fn parse_time(hour: &str, minute: &str) -> Result<TimeOfDay, String> {
    let hour = parse_number(hour).and_then(|h| u8::try_from(h).ok());
    let minute = parse_number(minute).and_then(|m| u8::try_from(m).ok());
    hour.zip(minute)
        .and_then(|(hour, minute)| TimeOfDay::new(hour, minute))
        .ok_or_else(|| String::from("Enter the time as hour 0–23 and minute 0–59."))
}

/// Trimmed name and prompt, or why the routine cannot be saved.
pub(super) fn validate_text(name: &str, prompt: &str) -> Result<(String, String), String> {
    let name = name.trim();
    let prompt = prompt.trim();
    if name.is_empty() {
        return Err(String::from("Give the routine a name."));
    }
    if prompt.is_empty() {
        return Err(String::from("Write the prompt the agent runs."));
    }
    Ok((name.to_owned(), prompt.to_owned()))
}

#[cfg(test)]
mod tests;
