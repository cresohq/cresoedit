//! Words for the routines list: when a run happens, and how a run ended.

use creso_pilot::routine::calendar::{CivilDate, TimeOfDay, Weekday};
use creso_pilot::routine::{Routine, RunRecord, RunResult};
use jiff::Timestamp;
use jiff::tz::TimeZone;

use creso_ui_shared::view_helpers::Tone;

/// Short month names.
const MONTHS: [creso_i18n::Key; 12] = [
    tr_key!("routines.routines.jan"),
    tr_key!("routines.routines.feb"),
    tr_key!("routines.routines.mar"),
    tr_key!("routines.routines.apr"),
    tr_key!("routines.routines.may"),
    tr_key!("routines.routines.jun"),
    tr_key!("routines.routines.jul"),
    tr_key!("routines.routines.aug"),
    tr_key!("routines.routines.sep"),
    tr_key!("routines.routines.oct"),
    tr_key!("routines.routines.nov"),
    tr_key!("routines.routines.dec"),
];

/// `Today 08:00`, `Tomorrow 08:00`, `Yesterday 08:00`, `Mon, Dec 14 08:00`, or with the year when
/// it differs from `now`'s (`Jan 4, 2028 08:00`).
pub(super) fn when_label(at: i64, now: i64, tz: &TimeZone, twelve_hour: bool) -> String {
    let Some((date, time)) = local_parts(at, tz) else {
        return String::from("—");
    };
    let today = local_parts(now, tz).map(|(date, _)| date);
    let time = time.label(twelve_hour);
    let offset = today.map(|today| date.epoch_day() - today.epoch_day());
    let month = MONTHS
        .get(usize::from(date.month.saturating_sub(1)))
        .map_or("?", |month| month.text());
    match offset {
        Some(0) => tr!("routines.routines.today", time),
        Some(1) => tr!("routines.routines.tomorrow", time),
        Some(-1) => tr!("routines.routines.yesterday", time),
        _ if today.is_some_and(|today| today.year == date.year) => {
            let weekday = Weekday::short(date.weekday());
            format!("{weekday}, {month} {} {time}", date.day)
        }
        _ => format!("{month} {}, {} {time}", date.day, date.year),
    }
}

fn local_parts(at: i64, tz: &TimeZone) -> Option<(CivilDate, TimeOfDay)> {
    let zoned = Timestamp::from_second(at)
        .ok()?
        .to_zoned_datetime(tz.clone());
    let date = CivilDate::new(
        i32::from(zoned.year()),
        u8::try_from(zoned.month()).ok()?,
        u8::try_from(zoned.day()).ok()?,
    )?;
    let time = TimeOfDay::new(
        u8::try_from(zoned.hour()).ok()?,
        u8::try_from(zoned.minute()).ok()?,
    )?;
    Some((date, time))
}

/// The "next run" line of a routine.
pub(super) fn next_run_label(
    routine: &Routine,
    now: i64,
    tz: &TimeZone,
    twelve_hour: bool,
) -> String {
    if routine.paused {
        return String::from(tr!("routines.routines.paused"));
    }
    routine.next_run(tz).map_or_else(
        || String::from(tr!("routines.routines.no_more_runs")),
        |at| {
            tr!(
                "routines.routines.next_run",
                twelve_hour = when_label(at, now, tz, twelve_hour)
            )
        },
    )
}

/// Color of a run result.
pub(super) const fn result_tone(result: RunResult) -> Tone {
    match result {
        RunResult::Done => Tone::Success,
        RunResult::Failed => Tone::Danger,
        RunResult::Skipped => Tone::Warning,
        RunResult::Running | RunResult::Stopped => Tone::Neutral,
    }
}

/// `Today 08:00 · Claude · Run by hand · Every provider reached its usage limit`.
pub(super) fn run_line(run: &RunRecord, now: i64, tz: &TimeZone, twelve_hour: bool) -> String {
    let mut parts = vec![when_label(run.started_at, now, tz, twelve_hour)];
    if let Some(provider) = run.provider {
        parts.push(provider.display_name().to_owned());
    }
    if !run.scheduled {
        parts.push(String::from(tr!("routines.routines.run_by_hand")));
    }
    if !run.detail.trim().is_empty() {
        parts.push(run.detail.clone());
    }
    parts.join(" · ")
}

#[cfg(test)]
mod tests {
    use creso_agents::ProviderId;
    use creso_pilot::routine::calendar::{CivilDate, TimeOfDay};
    use creso_pilot::routine::next_run::local_instant;
    use creso_pilot::routine::{RunRecord, RunResult};
    use jiff::tz::TimeZone;

    use super::{result_tone, run_line, when_label};
    use creso_ui_shared::view_helpers::Tone;

    fn at(year: i32, month: u8, day: u8, hour: u8) -> Result<i64, String> {
        let date = CivilDate::new(year, month, day).ok_or("date")?;
        local_instant(date, TimeOfDay { hour, minute: 0 }, &TimeZone::UTC)
            .ok_or_else(|| String::from("instant"))
    }

    #[test]
    fn labels_are_relative_to_today() -> Result<(), String> {
        let tz = TimeZone::UTC;
        let now = at(2026, 12, 13, 12)?;
        assert_eq!(
            when_label(at(2026, 12, 13, 8)?, now, &tz, false),
            "Today 08:00"
        );
        assert_eq!(
            when_label(at(2026, 12, 14, 8)?, now, &tz, true),
            "Tomorrow 8:00 AM"
        );
        assert_eq!(
            when_label(at(2026, 12, 12, 20)?, now, &tz, false),
            "Yesterday 20:00"
        );
        assert_eq!(
            when_label(at(2026, 12, 21, 8)?, now, &tz, false),
            "Mon, Dec 21 08:00"
        );
        assert_eq!(
            when_label(at(2027, 1, 4, 8)?, now, &tz, false),
            "Jan 4, 2027 08:00"
        );
        Ok(())
    }

    #[test]
    fn run_lines_name_what_matters() -> Result<(), String> {
        let tz = TimeZone::UTC;
        let now = at(2026, 12, 13, 12)?;
        let mut run = RunRecord::started(at(2026, 12, 13, 8)?, false);
        run.provider = Some(ProviderId::Claude);
        run.result = RunResult::Skipped;
        run.detail = String::from("Every provider reached its usage limit");
        assert_eq!(
            run_line(&run, now, &tz, false),
            "Today 08:00 · Claude Code · Run by hand · Every provider reached its usage limit"
        );
        assert_eq!(result_tone(run.result), Tone::Warning);
        Ok(())
    }
}
