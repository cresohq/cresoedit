//! The Pilot's run state machine.
//!
//! Pure: [`transition`] maps a state and an event to the next state and the actions the runner
//! performs (load the queue, prepare a worktree, start an agent, …). Events that do not fit the
//! current state (late replies after Stop, double clicks) change nothing.

use serde::{Deserialize, Serialize};

/// Step of the current issue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RunPhase {
    /// Labeling the issue and creating its worktree.
    Preparing,
    /// An agent works on the issue.
    Working,
    /// Checking the result, opening the PR or merging, cleaning up.
    Finishing,
}

impl RunPhase {
    /// Label for the Pilot view.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Preparing => "Preparing",
            Self::Working => "Agent working",
            Self::Finishing => "Finishing",
        }
    }
}

/// Where the Pilot is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PilotState {
    /// Stopped. Does nothing.
    Idle,
    /// Loading the queue to pick the next issue.
    Picking,
    /// Working on an issue.
    Working {
        /// Issue number.
        issue: u64,
        /// Current step.
        phase: RunPhase,
        /// Index into the issue's provider order.
        provider: usize,
        /// Pause after this issue.
        pause_requested: bool,
    },
    /// No provider is available; one timer retries the issue.
    Waiting {
        /// Issue number.
        issue: u64,
    },
    /// Paused between issues.
    Paused,
    /// Stop (or Pause) was pressed while a background step of the issue runs; the issue is
    /// given back (or its result recorded) before the Pilot rests.
    Stopping {
        /// Issue number.
        issue: u64,
        /// Rest in `Paused` instead of `Idle`.
        then_pause: bool,
    },
}

impl PilotState {
    /// The issue being worked on, if any.
    pub const fn issue(self) -> Option<u64> {
        match self {
            Self::Working { issue, .. }
            | Self::Waiting { issue }
            | Self::Stopping { issue, .. } => Some(issue),
            Self::Idle | Self::Picking | Self::Paused => None,
        }
    }

    /// `true` while the Pilot runs or is paused (the sidebar indicator is shown).
    pub const fn is_active(self) -> bool {
        !matches!(self, Self::Idle)
    }

    /// Short status label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Idle => "Idle",
            Self::Picking => "Picking the next issue",
            Self::Working {
                pause_requested: true,
                ..
            } => "Pausing after this issue",
            Self::Working { .. } => "Running",
            Self::Waiting { .. } => "Waiting for a provider",
            Self::Paused => "Paused",
            Self::Stopping { .. } => "Stopping…",
        }
    }
}

/// Input to the machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PilotEvent {
    /// Play button.
    Play,
    /// Pause button.
    Pause,
    /// Stop button.
    Stop,
    /// The queue was loaded; the next ready issue, if any.
    QueueLoaded(Option<u64>),
    /// Loading the queue failed.
    QueueFailed,
    /// Worktree and labels are ready.
    Prepared,
    /// Preparing the issue failed.
    PrepareFailed,
    /// The runner started the provider at this index.
    AgentStarted(usize),
    /// No provider at or after the requested index is available.
    NoProviderAvailable,
    /// The current provider failed; try the next one.
    ProviderFailed,
    /// The agent finished its run.
    AgentFinished,
    /// The issue's result was recorded (or the issue given back) and the worktree removed.
    Finished,
    /// The retry timer fired.
    RetryDue,
}

/// Work the runner performs after a transition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PilotAction {
    /// Load issues and pick the next ready one.
    LoadQueue,
    /// Label the issue and create its worktree.
    PrepareIssue(u64),
    /// Start the first available provider at or after `from` for `issue`.
    StartAgent {
        /// Issue number.
        issue: u64,
        /// First provider index to try.
        from: usize,
    },
    /// Check the result, open the PR or merge, record it, and clean up; then send `Finished`.
    FinishIssue(u64),
    /// Record a failure for an issue that could not be prepared, clean up; then send `Finished`.
    FailIssue(u64),
    /// Cancel the agent, give the issue back to the queue, and remove its worktree; then send
    /// `Finished`.
    AbortIssue(u64),
    /// Start the single retry timer.
    ScheduleRetry,
    /// Drop the retry timer.
    CancelRetry,
    /// Tell the user the queue is empty.
    NotifyQueueEmpty,
    /// Tell the user no provider is available.
    NotifyNoProvider,
}

/// Applies `event` to `state`.
pub fn transition(state: PilotState, event: PilotEvent) -> (PilotState, Vec<PilotAction>) {
    use PilotEvent as E;
    match event {
        E::Play => on_play(state),
        E::Pause => on_pause(state),
        E::Stop => on_stop(state),
        E::QueueLoaded(next) => on_queue_loaded(state, next),
        E::QueueFailed if state == PilotState::Picking => (PilotState::Idle, Vec::new()),
        _ if matches!(state, PilotState::Stopping { .. }) => on_stopping(state, event),
        E::RetryDue => match state {
            PilotState::Waiting { issue } => (
                working(issue, RunPhase::Working, 0),
                vec![PilotAction::StartAgent { issue, from: 0 }],
            ),
            _ => (state, Vec::new()),
        },
        _ => match state {
            PilotState::Working {
                issue,
                phase,
                provider,
                pause_requested,
            } => on_issue_event(
                IssueRun {
                    issue,
                    phase,
                    provider,
                    pause_requested,
                },
                event,
            )
            .unwrap_or((state, Vec::new())),
            _ => (state, Vec::new()),
        },
    }
}

/// Fields of [`PilotState::Working`].
#[derive(Clone, Copy)]
struct IssueRun {
    issue: u64,
    phase: RunPhase,
    provider: usize,
    pause_requested: bool,
}

impl IssueRun {
    const fn state(self) -> PilotState {
        PilotState::Working {
            issue: self.issue,
            phase: self.phase,
            provider: self.provider,
            pause_requested: self.pause_requested,
        }
    }

    const fn with_phase(mut self, phase: RunPhase) -> PilotState {
        self.phase = phase;
        self.state()
    }
}

fn on_play(state: PilotState) -> (PilotState, Vec<PilotAction>) {
    match state {
        PilotState::Idle | PilotState::Paused => {
            (PilotState::Picking, vec![PilotAction::LoadQueue])
        }
        PilotState::Working {
            issue,
            phase,
            provider,
            ..
        } => (
            PilotState::Working {
                issue,
                phase,
                provider,
                pause_requested: false,
            },
            Vec::new(),
        ),
        PilotState::Waiting { issue } => (
            working(issue, RunPhase::Working, 0),
            vec![
                PilotAction::CancelRetry,
                PilotAction::StartAgent { issue, from: 0 },
            ],
        ),
        PilotState::Picking | PilotState::Stopping { .. } => (state, Vec::new()),
    }
}

fn on_pause(state: PilotState) -> (PilotState, Vec<PilotAction>) {
    match state {
        PilotState::Picking => (PilotState::Paused, Vec::new()),
        PilotState::Working {
            issue,
            phase,
            provider,
            ..
        } => (
            PilotState::Working {
                issue,
                phase,
                provider,
                pause_requested: true,
            },
            Vec::new(),
        ),
        PilotState::Waiting { issue } => (
            PilotState::Stopping {
                issue,
                then_pause: true,
            },
            vec![PilotAction::CancelRetry, PilotAction::AbortIssue(issue)],
        ),
        PilotState::Idle | PilotState::Paused | PilotState::Stopping { .. } => (state, Vec::new()),
    }
}

fn on_stop(state: PilotState) -> (PilotState, Vec<PilotAction>) {
    let stopping = |issue| PilotState::Stopping {
        issue,
        then_pause: false,
    };
    match state {
        // The agent is cancelled right away.
        PilotState::Working {
            issue,
            phase: RunPhase::Working,
            ..
        } => (stopping(issue), vec![PilotAction::AbortIssue(issue)]),
        // Preparing or finishing runs in the background: wait for it, then give the issue back
        // (or keep the recorded result).
        PilotState::Working { issue, .. } | PilotState::Stopping { issue, .. } => {
            (stopping(issue), Vec::new())
        }
        PilotState::Waiting { issue } => (
            stopping(issue),
            vec![PilotAction::CancelRetry, PilotAction::AbortIssue(issue)],
        ),
        PilotState::Idle | PilotState::Picking | PilotState::Paused => {
            (PilotState::Idle, Vec::new())
        }
    }
}

/// Events while stopping: in-flight steps end, then the Pilot rests.
fn on_stopping(state: PilotState, event: PilotEvent) -> (PilotState, Vec<PilotAction>) {
    let PilotState::Stopping { issue, then_pause } = state else {
        return (state, Vec::new());
    };
    match event {
        PilotEvent::Prepared | PilotEvent::PrepareFailed => {
            (state, vec![PilotAction::AbortIssue(issue)])
        }
        PilotEvent::Finished if then_pause => (PilotState::Paused, Vec::new()),
        PilotEvent::Finished => (PilotState::Idle, Vec::new()),
        _ => (state, Vec::new()),
    }
}

fn on_queue_loaded(state: PilotState, next: Option<u64>) -> (PilotState, Vec<PilotAction>) {
    match (state, next) {
        (PilotState::Picking, Some(issue)) => (
            working(issue, RunPhase::Preparing, 0),
            vec![PilotAction::PrepareIssue(issue)],
        ),
        (PilotState::Picking, None) => (PilotState::Idle, vec![PilotAction::NotifyQueueEmpty]),
        _ => (state, Vec::new()),
    }
}

/// Progress events of the current issue; `None` when the event does not fit its phase.
fn on_issue_event(run: IssueRun, event: PilotEvent) -> Option<(PilotState, Vec<PilotAction>)> {
    use PilotEvent as E;
    use RunPhase as P;
    let issue = run.issue;
    Some(match (run.phase, event) {
        (P::Preparing, E::Prepared) => (
            IssueRun { provider: 0, ..run }.with_phase(P::Working),
            vec![PilotAction::StartAgent { issue, from: 0 }],
        ),
        (P::Preparing, E::PrepareFailed) => (
            run.with_phase(P::Finishing),
            vec![PilotAction::FailIssue(issue)],
        ),
        (P::Working, E::AgentStarted(provider)) => {
            (IssueRun { provider, ..run }.state(), Vec::new())
        }
        (P::Working, E::NoProviderAvailable) => (
            PilotState::Waiting { issue },
            vec![PilotAction::ScheduleRetry, PilotAction::NotifyNoProvider],
        ),
        (P::Working, E::ProviderFailed) => (
            run.state(),
            vec![PilotAction::StartAgent {
                issue,
                from: run.provider.saturating_add(1),
            }],
        ),
        (P::Working, E::AgentFinished) => (
            run.with_phase(P::Finishing),
            vec![PilotAction::FinishIssue(issue)],
        ),
        (P::Finishing, E::Finished) if run.pause_requested => (PilotState::Paused, Vec::new()),
        (P::Finishing, E::Finished) => (PilotState::Picking, vec![PilotAction::LoadQueue]),
        _ => return None,
    })
}

const fn working(issue: u64, phase: RunPhase, provider: usize) -> PilotState {
    PilotState::Working {
        issue,
        phase,
        provider,
        pause_requested: false,
    }
}

#[cfg(test)]
mod tests;
