//! Read-only Creso Pilot overview for the Companion: DTOs, their mapping from the Pilot state,
//! and the notification hints sent when an issue ends or no provider is available.

#[cfg(test)]
mod tests;

use creso_agents::ProviderId;
use creso_github::IssueSummary;
use creso_pilot::{IssueResult, ManualTestList, PilotState, Platform, QueueEntry, ResultKind};
use serde::{Deserialize, Serialize};

/// Results shown on the phone.
const MAX_RESULTS: usize = 10;
/// Queue entries shown on the phone.
const MAX_QUEUE: usize = 20;
/// Opening the Companion's Pilot screen reloads a queue older than this (seconds).
pub const QUEUE_STALE_SECS: u64 = 60;

/// Pilot button pressed in the Companion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PilotControl {
    /// Start (or continue) working through the queue.
    Play,
    /// Finish the current issue, then pause.
    Pause,
    /// Stop and give the current issue back.
    Stop,
    /// Reload the queue from GitHub (the Refresh button).
    Refresh,
    /// Reload the queue only when it is older than [`QUEUE_STALE_SECS`] (screen opened).
    RefreshIfStale,
}

/// `true` when the Companion's Pilot screen should reload a queue loaded at `loaded_at`.
///
/// `loaded_at` and `now` are Unix seconds (`None` = never loaded). A load time in the future
/// (the clock was set back) counts as stale, so it is replaced by a fresh one.
pub const fn queue_is_stale(loaded_at: Option<u64>, now: u64) -> bool {
    match loaded_at {
        Some(loaded_at) => loaded_at > now || now - loaded_at >= QUEUE_STALE_SECS,
        None => true,
    }
}

/// Coarse Pilot state for the Companion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PilotRunState {
    /// Stopped.
    Idle,
    /// Picking or working on an issue.
    Running,
    /// Paused between issues (or pausing after the current one).
    Paused,
    /// Waiting for a provider.
    Waiting,
}

/// The issue being worked on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PilotCurrentDto {
    /// Issue number.
    pub number: u64,
    /// Issue title.
    pub title: String,
    /// Issue URL.
    pub url: String,
    /// Phase label ("Agent working", …).
    pub phase: String,
    /// Provider display name, when an agent runs.
    pub provider: Option<String>,
    /// Unix seconds when work started (the phone computes the elapsed time).
    pub started_at: u64,
    /// Chat of the agent run (opens in the Companion's chat view).
    pub chat_id: Option<String>,
}

/// A queued issue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PilotQueueItemDto {
    /// Issue number.
    pub number: u64,
    /// Issue title.
    pub title: String,
    /// Issue URL.
    pub url: String,
    /// Open dependencies.
    pub waiting_on: Vec<u64>,
    /// "Needs Linux" / "Needs macOS" when the issue is for another platform than the desktop's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub needs: Option<String>,
}

/// A finished issue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PilotResultDto {
    /// Issue number.
    pub number: u64,
    /// Issue title.
    pub title: String,
    /// `merged`, `pr_open`, `blocked`, or `failed`.
    pub kind: ResultKind,
    /// Display label of `kind`.
    pub label: String,
    /// GitHub link.
    pub url: Option<String>,
    /// Short explanation.
    pub detail: String,
    /// Provider display name.
    pub provider: Option<String>,
    /// Unix seconds when the issue ended.
    pub finished_at: u64,
}

/// One manual test entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManualTestDto {
    /// Heading (`#12 Title`).
    pub heading: String,
    /// Marked as tested.
    pub tested: bool,
    /// Notes (Markdown).
    pub body: String,
}

/// Everything the Companion's Pilot section shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PilotStatusDto {
    /// Coarse state.
    pub state: PilotRunState,
    /// Status label from the desktop.
    pub state_label: String,
    /// Current issue.
    pub current: Option<PilotCurrentDto>,
    /// Unix seconds of the next retry while waiting.
    pub retry_at: Option<u64>,
    /// Next issues in order.
    pub queue: Vec<PilotQueueItemDto>,
    /// Latest results, newest first.
    pub results: Vec<PilotResultDto>,
    /// Manual test list.
    pub manual_tests: Vec<ManualTestDto>,
    /// The Pilot can be started from the Companion (set up and confirmed on the desktop).
    #[serde(default)]
    pub can_start: bool,
    /// Why it cannot be started, when it is idle or paused.
    #[serde(default)]
    pub start_blocker: Option<String>,
    /// Issues finished since the desktop started; grows by one per finished issue, so new
    /// results are told apart from archived or restored ones.
    #[serde(default)]
    pub finished: u64,
    /// The desktop is loading the queue from GitHub.
    #[serde(default)]
    pub queue_loading: bool,
    /// Unix seconds when the queue was last loaded (`None` = not loaded since the app started).
    #[serde(default)]
    pub queue_loaded_at: Option<u64>,
    /// Error shown in the desktop's Pilot view (for example the queue could not be loaded).
    #[serde(default)]
    pub error: Option<String>,
}

/// The issue being worked on, as the desktop knows it.
#[derive(Debug, Clone, Copy)]
pub struct PilotCurrentSource<'a> {
    /// The issue.
    pub issue: &'a IssueSummary,
    /// Provider of the running agent.
    pub provider: Option<ProviderId>,
    /// Unix seconds when work started.
    pub started_at: u64,
    /// Chat of the agent run.
    pub chat_id: Option<&'a str>,
}

/// Borrowed Pilot state to map from.
#[derive(Debug, Clone, Copy)]
pub struct PilotSource<'a> {
    /// State machine state.
    pub state: PilotState,
    /// Current issue.
    pub current: Option<PilotCurrentSource<'a>>,
    /// Next retry while waiting.
    pub retry_at: Option<u64>,
    /// Queue.
    pub queue: &'a [QueueEntry],
    /// Results, oldest first.
    pub results: &'a [IssueResult],
    /// Manual test list.
    pub manual_tests: &'a ManualTestList,
    /// Why Play is not possible (not set up, not confirmed, `gh` missing), if it is not.
    pub start_blocker: Option<&'a str>,
    /// Issues finished since the desktop started.
    pub finished: u64,
    /// The queue is being loaded.
    pub queue_loading: bool,
    /// Unix seconds of the last successful queue load.
    pub queue_loaded_at: Option<u64>,
    /// Error shown in the desktop's Pilot view.
    pub error: Option<&'a str>,
}

/// Maps the desktop's Pilot state to the Companion DTO.
pub fn pilot_status_dto(source: &PilotSource<'_>) -> PilotStatusDto {
    let state = match source.state {
        PilotState::Idle => PilotRunState::Idle,
        PilotState::Paused
        | PilotState::Working {
            pause_requested: true,
            ..
        } => PilotRunState::Paused,
        PilotState::Waiting { .. } => PilotRunState::Waiting,
        PilotState::Picking | PilotState::Working { .. } | PilotState::Stopping { .. } => {
            PilotRunState::Running
        }
    };
    let phase = match source.state {
        PilotState::Working { phase, .. } => phase.label(),
        other => other.label(),
    };
    let startable = matches!(source.state, PilotState::Idle | PilotState::Paused);
    PilotStatusDto {
        can_start: startable && source.start_blocker.is_none(),
        finished: source.finished,
        queue_loading: source.queue_loading,
        queue_loaded_at: source.queue_loaded_at,
        error: source.error.map(ToOwned::to_owned),
        start_blocker: startable
            .then_some(source.start_blocker)
            .flatten()
            .map(ToOwned::to_owned),
        state,
        state_label: source.state.label().to_owned(),
        current: source.current.map(|current| PilotCurrentDto {
            number: current.issue.number,
            title: current.issue.title.clone(),
            url: current.issue.url.clone(),
            phase: phase.to_owned(),
            provider: current.provider.map(|p| p.display_name().to_owned()),
            started_at: current.started_at,
            chat_id: current.chat_id.map(ToOwned::to_owned),
        }),
        retry_at: matches!(state, PilotRunState::Waiting)
            .then_some(source.retry_at)
            .flatten(),
        queue: source
            .queue
            .iter()
            .take(MAX_QUEUE)
            .map(|entry| PilotQueueItemDto {
                number: entry.issue.number,
                title: entry.issue.title.clone(),
                url: entry.issue.url.clone(),
                waiting_on: entry.waiting_on.clone(),
                needs: entry.needs.map(Platform::needs_label),
            })
            .collect(),
        results: source
            .results
            .iter()
            .rev()
            .take(MAX_RESULTS)
            .map(|result| PilotResultDto {
                number: result.issue,
                title: result.title.clone(),
                kind: result.kind,
                label: result.kind.label().to_owned(),
                url: result.url.clone(),
                detail: result.detail.clone(),
                provider: result.provider.map(|p| p.display_name().to_owned()),
                finished_at: result.finished_at,
            })
            .collect(),
        manual_tests: source
            .manual_tests
            .entries
            .iter()
            .map(|entry| ManualTestDto {
                heading: entry.heading.clone(),
                tested: entry.tested,
                body: entry.body.clone(),
            })
            .collect(),
    }
}

/// `kind` of [`crate::ServerEvent::NotificationHint`] for finished issues.
pub const HINT_ISSUE_DONE: &str = "pilot_issue_done";
/// `kind` of [`crate::ServerEvent::NotificationHint`] when no provider is available.
pub const HINT_NO_PROVIDER: &str = "pilot_no_provider";

/// Notification hints between two snapshots: one per newly finished issue, and one when the
/// Pilot starts waiting for a provider. Returns `(kind, message)` pairs.
///
/// Newly finished issues are the newest results, as many as the desktop's finish counter grew.
/// Archiving or restoring results on the desktop does not change the counter, so it sends no
/// hints.
pub fn pilot_hints(
    previous: Option<&PilotStatusDto>,
    next: &PilotStatusDto,
) -> Vec<(&'static str, String)> {
    let Some(previous) = previous else {
        return Vec::new();
    };
    let new_results =
        usize::try_from(next.finished.saturating_sub(previous.finished)).unwrap_or(usize::MAX);
    let mut hints: Vec<(&'static str, String)> = next
        .results
        .iter()
        .take(new_results)
        .map(|r| {
            (
                HINT_ISSUE_DONE,
                format!("#{} {} — {}", r.number, r.title, r.label),
            )
        })
        .collect();
    hints.reverse();
    if next.state == PilotRunState::Waiting && previous.state != PilotRunState::Waiting {
        hints.push((
            HINT_NO_PROVIDER,
            String::from("No provider is available. Creso Pilot retries automatically."),
        ));
    }
    hints
}
