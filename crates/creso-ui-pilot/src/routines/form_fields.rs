//! The routine form without GPUI: quick choice labels, the values the custom fields start
//! with, and turning the typed values into a [`Schedule`].

use creso_pilot::routine::calendar::{CivilDate, TimeOfDay, WeekdaySet};
use creso_pilot::routine::schedule::{Ends, MAX_EVERY, QuickRepeat, RepeatUnit, Schedule};

use super::describe::{monthly_on, weekly_on};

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

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Never => tr!("routines.form_fields.never"),
            Self::OnDate => tr!("routines.form_fields.on_a_date"),
            Self::AfterRuns => tr!("routines.form_fields.after_n_runs"),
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
        QuickRepeat::Daily => String::from(tr!("routines.form_fields.daily")),
        QuickRepeat::Weekdays => String::from(tr!("routines.form_fields.every_weekday")),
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
            weekly_on(day)
        }
        QuickRepeat::Monthly => {
            let day = if own { current.month_day() } else { today.day };
            monthly_on(day)
        }
        QuickRepeat::Custom => String::from(tr!("routines.form_fields.custom")),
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
        .ok_or_else(|| {
            tr!(
                "routines.form_fields.repeat_every_1_to",
                max_every = MAX_EVERY,
                unit = creso_i18n::library_text(fields.unit.label())
            )
        })?;
    let start = CivilDate::parse(fields.start)
        .ok_or_else(|| String::from(tr!("routines.form_fields.enter_the_start_date_as_yyyy")))?;
    let month_day = if fields.unit == RepeatUnit::Months {
        parse_number(fields.month_day)
            .and_then(|day| u8::try_from(day).ok())
            .filter(|day| (1..=31).contains(day))
            .ok_or_else(|| String::from(tr!("routines.form_fields.pick_a_day_of_the_month")))?
    } else {
        0
    };
    let ends = match fields.ends {
        EndsChoice::Never => Ends::Never,
        EndsChoice::OnDate => {
            Ends::OnDate(CivilDate::parse(fields.end_date).ok_or_else(|| {
                String::from(tr!("routines.form_fields.enter_the_end_date_as_yyyy"))
            })?)
        }
        EndsChoice::AfterRuns => Ends::AfterRuns(
            parse_number(fields.end_runs)
                .filter(|runs| *runs >= 1)
                .ok_or_else(|| {
                    String::from(tr!("routines.form_fields.end_after_at_least_one_run"))
                })?,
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
        .ok_or_else(|| String::from(tr!("routines.form_fields.enter_the_time_as_hour_0")))
}

/// What happened to the edited routine elsewhere while the form was open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Conflict {
    Changed,
    Deleted,
}

/// Compares the version the form was opened with to the `current` one (`None`: deleted).
pub(super) fn conflict(opened: Option<&str>, current: Option<&str>) -> Option<Conflict> {
    match current {
        None => Some(Conflict::Deleted),
        Some(_) if current != opened => Some(Conflict::Changed),
        Some(_) => None,
    }
}

/// Trimmed name and prompt, or why the routine cannot be saved.
pub(super) fn validate_text(name: &str, prompt: &str) -> Result<(String, String), String> {
    let name = name.trim();
    let prompt = prompt.trim();
    if name.is_empty() {
        return Err(String::from(tr!(
            "routines.form_fields.give_the_routine_a_name"
        )));
    }
    if prompt.is_empty() {
        return Err(String::from(tr!(
            "routines.form_fields.write_the_prompt_the_agent_runs"
        )));
    }
    Ok((name.to_owned(), prompt.to_owned()))
}

#[cfg(test)]
mod tests;
