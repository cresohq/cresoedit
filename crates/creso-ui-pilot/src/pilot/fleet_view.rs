//! What the Pilot view and the sidebar indicator show for the coordinator's state: pure
//! functions, tested without GPUI.

use creso_pilot::{FleetMode, QueueEntry, RunStep, StopWait};
use creso_ui_shared::view_helpers::Tone;

/// The queue to show and pick from: retried issues first (otherwise in queue order), without
/// the issues that already run.
pub(super) fn queue_without_runs(
    mut queue: Vec<QueueEntry>,
    is_retry: impl Fn(u64) -> bool,
    is_running: impl Fn(u64) -> bool,
) -> Vec<QueueEntry> {
    queue.retain(|entry| !is_running(entry.issue.number));
    queue.sort_by_key(|entry| !is_retry(entry.issue.number));
    queue
}

/// What the Play button does, when it is offered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PlayButton {
    /// Starts (or resumes) working through the queue.
    Play,
    /// Retries the runs that wait for a provider now.
    RetryNow,
}

/// State of the header buttons and the status badge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct HeaderControls {
    /// The Play button, `None` while it is disabled.
    pub(super) play: Option<PlayButton>,
    /// Pause is offered.
    pub(super) can_pause: bool,
    /// The global Stop is offered.
    pub(super) can_stop: bool,
    /// Color of the status badge.
    pub(super) tone: Tone,
}

/// Header buttons for the coordinator's `mode` and the steps of its runs.
pub(super) fn header_controls(mode: FleetMode, steps: &[RunStep]) -> HeaderControls {
    let waiting = steps.contains(&RunStep::Waiting);
    let all_waiting = waiting && steps.iter().all(|step| *step == RunStep::Waiting);
    let retry_now = mode == FleetMode::Running && waiting;
    let play = if retry_now {
        Some(PlayButton::RetryNow)
    } else if matches!(mode, FleetMode::Idle | FleetMode::Paused) {
        Some(PlayButton::Play)
    } else {
        None
    };
    HeaderControls {
        play,
        can_pause: mode == FleetMode::Running,
        can_stop: mode != FleetMode::Idle || !steps.is_empty(),
        tone: match mode {
            FleetMode::Idle | FleetMode::Paused => Tone::Neutral,
            FleetMode::Stopping => Tone::Warning,
            FleetMode::Running if all_waiting => Tone::Warning,
            FleetMode::Running => Tone::Success,
        },
    }
}

/// `true` when the run's own Stop button is offered (not while it already stops or records a
/// failure).
pub(super) const fn can_stop_run(step: RunStep) -> bool {
    !matches!(
        step,
        RunStep::Failing
            | RunStep::Stopping(StopWait::Prepare | StopWait::Finish | StopWait::Abort)
    )
}

/// The sidebar indicator's text: the issue while one runs, the count while several do.
pub(super) fn indicator_label(label: &str, runs: usize, first: Option<u64>) -> String {
    match (runs, first) {
        (0, _) | (1, None) => tr!("pilot.fleet_view.creso_pilot_2", label),
        (1, Some(issue)) => tr!("pilot.fleet_view.creso_pilot", issue, label),
        (count, _) => tr!("pilot.fleet_view.creso_pilot_running", count, label),
    }
}

/// Text when no issue runs.
pub(super) fn idle_text(mode: FleetMode, picking: bool) -> &'static str {
    match mode {
        FleetMode::Running if picking => tr!("pilot.fleet_view.picking_the_next_issue"),
        FleetMode::Running => tr!("pilot.fleet_view.waiting_for_a_ready_issue"),
        FleetMode::Paused => tr!("pilot.fleet_view.paused_press_play_to_continue_with"),
        FleetMode::Stopping => tr!("pilot.fleet_view.stopping"),
        FleetMode::Idle => tr!("pilot.fleet_view.not_running_press_play_to_work"),
    }
}

#[cfg(test)]
mod tests;
