//! The Pilot's coordinator for several issues at the same time.
//!
//! Pure: [`FleetState::apply`] feeds an event to the coordinator and returns the work the runner
//! performs (load the queue, prepare a worktree, start an agent, …). Up to [`MAX_PARALLEL`] issues
//! run at once, each in its own slot (`1..=MAX_PARALLEL`, the lowest free one, kept for the whole
//! run so a per-slot build cache stays warm).
//!
//! Finishing an issue (opening the PR or merging) holds an integration lock: only one run
//! finishes at a time, the others wait in arrival order. When merging hits a conflict, the agent
//! gets one chance to resolve it in its chat before the issue fails.
//!
//! A run stopped on its own (its Stop button, or its chat stopped by hand) is *held*: it is not
//! picked again until the next Play from Idle or Paused (or a global Stop), so stopping an issue
//! never restarts it right away. When only held issues are ready and nothing else runs, the
//! Pilot rests as with an empty queue.
//!
//! While some runs work and a slot stays free because the last queue load failed or found too
//! few ready issues, the queue is loaded again on the retry timer ([`FleetAction::ScheduleRefill`]);
//! nothing is scheduled while idle or with every slot in use.
//!
//! Events that do not fit (unknown issues, late replies after Stop, double clicks) change nothing.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::settings::MAX_PARALLEL;

/// What the Pilot as a whole does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FleetMode {
    /// Stopped. No runs.
    Idle,
    /// Picks issues whenever a slot is free.
    Running,
    /// Picks nothing new; running issues finish.
    Paused,
    /// Stop was pressed; waits until every run has ended, then rests in `Idle`.
    Stopping,
}

/// What a stopped run still waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopWait {
    /// Preparing runs in the background; the issue is given back once it is done.
    Prepare,
    /// Finishing runs in the background; its result is kept.
    Finish,
    /// The issue is being given back.
    Abort,
}

/// Step of one run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunStep {
    /// Labeling the issue and creating its worktree.
    Preparing,
    /// An agent works on the issue.
    Working,
    /// The agent is done; waits for another run to finish first.
    AwaitingFinish,
    /// Checking the result, opening the PR or merging, cleaning up.
    Finishing,
    /// The agent resolves a merge conflict in its chat.
    ResolvingConflict,
    /// No provider is available; a retry is scheduled.
    Waiting,
    /// Recording a failure and cleaning up.
    Failing,
    /// Stop was pressed for this run.
    Stopping(StopWait),
}

impl RunStep {
    /// Label for the Pilot view.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Preparing => "Preparing",
            Self::Working => "Agent working",
            Self::AwaitingFinish => "Waiting to finish",
            Self::Finishing | Self::Failing => "Finishing",
            Self::ResolvingConflict => "Resolving conflicts",
            Self::Waiting => "Waiting for a provider",
            Self::Stopping(_) => "Stopping…",
        }
    }

    /// `true` while an agent of the run may be working.
    pub const fn agent_running(self) -> bool {
        matches!(self, Self::Working | Self::ResolvingConflict)
    }

    /// `true` while the run holds the integration lock.
    const fn holds_lock(self) -> bool {
        matches!(self, Self::Finishing | Self::Stopping(StopWait::Finish))
    }
}

/// One issue in flight.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Run {
    /// Slot of the run (`1..=MAX_PARALLEL`), stable for the whole run.
    pub slot: u8,
    /// Current step.
    pub step: RunStep,
    /// Index into the issue's provider order.
    pub provider: usize,
    /// The agent already had its one chance to resolve a merge conflict.
    pub conflict_retry_used: bool,
    /// The run resolves a merge conflict: every agent start of this phase (another provider,
    /// a retry after waiting) gets the conflict prompt. Cleared when the agent finishes.
    pub resolving_conflict: bool,
    /// Unique per run of the coordinator: tells a late callback of an earlier run of the same
    /// issue apart from the current one.
    pub generation: u64,
}

/// Input to the coordinator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FleetEvent {
    /// Play button.
    Play,
    /// Pause button: nothing new is picked, running issues finish.
    Pause,
    /// Global Stop button: every run is stopped.
    Stop,
    /// Stop button of one run: only this issue is given back.
    StopIssue(u64),
    /// The parallel-issues setting changed (clamped to `1..=MAX_PARALLEL`).
    SetMaxParallel(u8),
    /// The queue was loaded; the ready issues in queue order.
    QueueLoaded(Vec<u64>),
    /// Loading the queue failed.
    QueueFailed,
    /// Worktree and labels of the issue are ready.
    Prepared(u64),
    /// Preparing the issue failed.
    PrepareFailed(u64),
    /// The runner started the provider at this index for the issue.
    AgentStarted(u64, usize),
    /// No provider at or after the requested index is available for the issue.
    NoProviderAvailable(u64),
    /// The issue's current provider failed; try the next one.
    ProviderFailed(u64),
    /// The issue's agent finished its turn.
    AgentFinished(u64),
    /// The issue's result was recorded (or the issue given back) and its worktree removed.
    Finished(u64),
    /// Finishing the issue hit a merge conflict; nothing was recorded or cleaned up.
    MergeConflict(u64),
    /// The issue's retry timer fired.
    RetryDue(u64),
    /// The refill timer fired: load the queue again for the free slots.
    RefillDue,
}

/// Work the runner performs after an event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FleetAction {
    /// Load issues; then send `QueueLoaded` or `QueueFailed`.
    LoadQueue,
    /// Label the issue and create its worktree for `slot`.
    PrepareIssue {
        /// Issue number.
        issue: u64,
        /// Slot of the run.
        slot: u8,
    },
    /// Start the first available provider at or after `from` for `issue`.
    StartAgent {
        /// Issue number.
        issue: u64,
        /// First provider index to try.
        from: usize,
        /// The run resolves a merge conflict: start with the conflict prompt.
        conflict: bool,
    },
    /// Check the result, open the PR or merge, record it, and clean up; then send `Finished`
    /// (or `MergeConflict` without recording anything).
    FinishIssue(u64),
    /// Record a failure for the issue, clean up; then send `Finished`.
    FailIssue(u64),
    /// Cancel the agent, give the issue back to the queue, and remove its worktree; then send
    /// `Finished`.
    AbortIssue(u64),
    /// Send the conflict prompt into the issue's chat; then send `AgentFinished` when it is done.
    ResolveConflict(u64),
    /// Schedule the issue's retry; the runner keeps one timer for the earliest retry.
    ScheduleRetry(u64),
    /// Drop the issue's retry.
    CancelRetry(u64),
    /// Load the queue again after the retry interval (send `RefillDue`), for free slots.
    ScheduleRefill,
    /// Drop the scheduled refill.
    CancelRefill,
    /// Tell the user the queue is empty.
    NotifyQueueEmpty,
    /// Tell the user no provider is available for the issue.
    NotifyNoProvider(u64),
}

/// The coordinator's state: mode, queue load in flight, and the runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FleetState {
    mode: FleetMode,
    /// A queue load is in flight (at most one at a time).
    picking: bool,
    max_parallel: u8,
    runs: BTreeMap<u64, Run>,
    /// Runs waiting for the integration lock, oldest first.
    finish_queue: VecDeque<u64>,
    /// Issues stopped on their own; not picked again until the next Play from rest.
    held: BTreeSet<u64>,
    /// The last queue load failed or left a slot free.
    refill_pending: bool,
    /// Generation of the next run.
    next_generation: u64,
}

impl Default for FleetState {
    fn default() -> Self {
        Self::new(1)
    }
}

const fn clamp_parallel(max: u8) -> u8 {
    if max < 1 {
        1
    } else if max > MAX_PARALLEL {
        MAX_PARALLEL
    } else {
        max
    }
}

impl FleetState {
    /// An idle coordinator that runs up to `max_parallel` issues (clamped to `1..=MAX_PARALLEL`).
    pub const fn new(max_parallel: u8) -> Self {
        Self {
            mode: FleetMode::Idle,
            picking: false,
            max_parallel: clamp_parallel(max_parallel),
            runs: BTreeMap::new(),
            finish_queue: VecDeque::new(),
            held: BTreeSet::new(),
            refill_pending: false,
            next_generation: 0,
        }
    }

    /// Current mode.
    pub const fn mode(&self) -> FleetMode {
        self.mode
    }

    /// `true` while a queue load is in flight.
    pub const fn is_picking(&self) -> bool {
        self.picking
    }

    /// The parallel-issues setting in effect.
    pub const fn max_parallel(&self) -> u8 {
        self.max_parallel
    }

    /// Every run, by issue number.
    pub const fn runs(&self) -> &BTreeMap<u64, Run> {
        &self.runs
    }

    /// The run of `issue`, if it is in flight.
    pub fn run(&self, issue: u64) -> Option<&Run> {
        self.runs.get(&issue)
    }

    /// Slot of `issue`, if it is in flight.
    pub fn slot_of(&self, issue: u64) -> Option<u8> {
        self.runs.get(&issue).map(|run| run.slot)
    }

    /// `true` while an agent of `issue`'s run may be working (it counts as using its provider).
    pub fn agent_running(&self, issue: u64) -> bool {
        self.runs
            .get(&issue)
            .is_some_and(|run| run.step.agent_running())
    }

    /// `true` when `issue` was stopped on its own and is not picked until the next Play.
    pub fn is_held(&self, issue: u64) -> bool {
        self.held.contains(&issue)
    }

    /// `true` while a refill of free slots is due on the retry timer.
    pub fn wants_refill(&self) -> bool {
        self.refill_pending
            && self.mode == FleetMode::Running
            && !self.picking
            && !self.runs.is_empty()
            && self.free_slots() > 0
    }

    /// How many more issues may start now.
    pub fn free_slots(&self) -> usize {
        usize::from(self.max_parallel).saturating_sub(self.runs.len())
    }

    /// `true` while the Pilot runs, pauses, or stops (the sidebar indicator is shown).
    pub fn is_active(&self) -> bool {
        self.mode != FleetMode::Idle || !self.runs.is_empty()
    }

    /// Short status label.
    pub fn label(&self) -> &'static str {
        match self.mode {
            FleetMode::Idle => "Idle",
            FleetMode::Stopping => "Stopping…",
            FleetMode::Paused if self.runs.is_empty() => "Paused",
            FleetMode::Paused => "Pausing after the running issues",
            FleetMode::Running if self.runs.is_empty() => "Picking the next issue",
            FleetMode::Running if self.runs.values().all(|run| run.step == RunStep::Waiting) => {
                "Waiting for a provider"
            }
            FleetMode::Running => "Running",
        }
    }

    /// Applies `event` and returns the actions the runner performs, in order.
    pub fn apply(&mut self, event: FleetEvent) -> Vec<FleetAction> {
        let mut out = Vec::new();
        let refill_before = self.wants_refill();
        match event {
            FleetEvent::Play => self.on_play(&mut out),
            FleetEvent::Pause => self.on_pause(&mut out),
            FleetEvent::Stop => self.on_stop(&mut out),
            FleetEvent::StopIssue(issue) => {
                if self.runs.contains_key(&issue) {
                    self.held.insert(issue);
                }
                self.stop_run(issue, &mut out);
            }
            FleetEvent::RefillDue => {
                if self.wants_refill() {
                    self.fill(&mut out);
                }
            }
            FleetEvent::SetMaxParallel(max) => {
                self.max_parallel = clamp_parallel(max);
                self.fill(&mut out);
            }
            FleetEvent::QueueLoaded(ready) => self.on_queue_loaded(&ready, &mut out),
            FleetEvent::QueueFailed => self.on_queue_failed(),
            FleetEvent::Finished(issue) => self.on_finished(issue, &mut out),
            other => self.on_run_event(&other, &mut out),
        }
        self.grant_lock(&mut out);
        match (refill_before, self.wants_refill()) {
            (false, true) => out.push(FleetAction::ScheduleRefill),
            (true, false) => out.push(FleetAction::CancelRefill),
            _ => {}
        }
        out
    }

    /// Loads the queue when running with a free slot and no load in flight.
    fn fill(&mut self, out: &mut Vec<FleetAction>) {
        if self.mode == FleetMode::Running
            && !self.picking
            && self.runs.len() < usize::from(self.max_parallel)
        {
            self.picking = true;
            self.refill_pending = false;
            out.push(FleetAction::LoadQueue);
        }
    }

    fn on_play(&mut self, out: &mut Vec<FleetAction>) {
        match self.mode {
            FleetMode::Stopping => return,
            FleetMode::Idle | FleetMode::Paused => {
                // A new start: issues stopped on their own may be picked again.
                self.held.clear();
                self.mode = FleetMode::Running;
            }
            FleetMode::Running => {}
        }
        // Runs waiting for a provider try again right away.
        for (issue, run) in &mut self.runs {
            if run.step == RunStep::Waiting {
                out.push(FleetAction::CancelRetry(*issue));
                out.push(run.restart(*issue));
            }
        }
        self.fill(out);
    }

    fn on_pause(&mut self, out: &mut Vec<FleetAction>) {
        if self.mode != FleetMode::Running {
            return;
        }
        self.mode = FleetMode::Paused;
        // A run waiting for a provider would never finish: give it back.
        let waiting: Vec<u64> = self
            .runs
            .iter()
            .filter(|(_, run)| run.step == RunStep::Waiting)
            .map(|(issue, _)| *issue)
            .collect();
        for issue in waiting {
            self.stop_run(issue, out);
        }
    }

    fn on_stop(&mut self, out: &mut Vec<FleetAction>) {
        self.held.clear();
        self.refill_pending = false;
        if self.mode == FleetMode::Idle {
            return;
        }
        let issues: Vec<u64> = self.runs.keys().copied().collect();
        for issue in issues {
            self.stop_run(issue, out);
        }
        self.mode = if self.runs.is_empty() {
            FleetMode::Idle
        } else {
            FleetMode::Stopping
        };
    }

    /// Stops one run: cancels its agent right away, or waits for its background step.
    fn stop_run(&mut self, issue: u64, out: &mut Vec<FleetAction>) {
        let Some(run) = self.runs.get_mut(&issue) else {
            return;
        };
        run.step = match run.step {
            RunStep::Preparing => RunStep::Stopping(StopWait::Prepare),
            RunStep::Working | RunStep::ResolvingConflict | RunStep::AwaitingFinish => {
                out.push(FleetAction::AbortIssue(issue));
                RunStep::Stopping(StopWait::Abort)
            }
            RunStep::Waiting => {
                out.push(FleetAction::CancelRetry(issue));
                out.push(FleetAction::AbortIssue(issue));
                RunStep::Stopping(StopWait::Abort)
            }
            RunStep::Finishing => RunStep::Stopping(StopWait::Finish),
            RunStep::Failing | RunStep::Stopping(_) => return,
        };
        self.finish_queue.retain(|queued| *queued != issue);
    }

    fn on_queue_loaded(&mut self, ready: &[u64], out: &mut Vec<FleetAction>) {
        // Only the load this coordinator started counts.
        if !std::mem::replace(&mut self.picking, false) || self.mode != FleetMode::Running {
            return;
        }
        for &issue in ready {
            if self.runs.len() >= usize::from(self.max_parallel) {
                break;
            }
            // In flight already, or stopped on its own (held until the next Play).
            if self.runs.contains_key(&issue) || self.held.contains(&issue) {
                continue;
            }
            let slot = self.lowest_free_slot();
            let generation = self.next_generation;
            self.next_generation = self.next_generation.wrapping_add(1);
            self.runs.insert(
                issue,
                Run {
                    slot,
                    step: RunStep::Preparing,
                    provider: 0,
                    conflict_retry_used: false,
                    resolving_conflict: false,
                    generation,
                },
            );
            out.push(FleetAction::PrepareIssue { issue, slot });
        }
        if self.runs.is_empty() {
            // Nothing ready, or only issues the user stopped: rest as with an empty queue.
            self.mode = FleetMode::Idle;
            self.refill_pending = false;
            out.push(FleetAction::NotifyQueueEmpty);
        } else {
            // Too few ready issues for the free slots: look again later.
            self.refill_pending = self.free_slots() > 0;
        }
    }

    fn on_queue_failed(&mut self) {
        if !std::mem::replace(&mut self.picking, false) {
            return;
        }
        if self.mode == FleetMode::Running && self.runs.is_empty() {
            self.mode = FleetMode::Idle;
        } else {
            self.refill_pending = true;
        }
    }

    fn on_finished(&mut self, issue: u64, out: &mut Vec<FleetAction>) {
        let ends = self.runs.get(&issue).is_some_and(|run| {
            matches!(
                run.step,
                RunStep::Finishing
                    | RunStep::Failing
                    | RunStep::Stopping(StopWait::Finish | StopWait::Abort)
            )
        });
        if !ends {
            return;
        }
        self.runs.remove(&issue);
        self.finish_queue.retain(|queued| *queued != issue);
        if self.mode == FleetMode::Stopping && self.runs.is_empty() {
            self.mode = FleetMode::Idle;
        }
        self.fill(out);
    }

    /// Progress events of one run; events that do not fit its step change nothing.
    fn on_run_event(&mut self, event: &FleetEvent, out: &mut Vec<FleetAction>) {
        use FleetAction as A;
        use FleetEvent as E;
        use RunStep as S;
        let (E::Prepared(issue)
        | E::PrepareFailed(issue)
        | E::AgentStarted(issue, _)
        | E::NoProviderAvailable(issue)
        | E::ProviderFailed(issue)
        | E::AgentFinished(issue)
        | E::MergeConflict(issue)
        | E::RetryDue(issue)) = *event
        else {
            return;
        };
        let Some(run) = self.runs.get_mut(&issue) else {
            return;
        };
        match (run.step, event) {
            (S::Preparing, E::Prepared(_)) | (S::Waiting, E::RetryDue(_)) => {
                out.push(run.restart(issue));
            }
            (S::Stopping(StopWait::Prepare), E::Prepared(_) | E::PrepareFailed(_))
            | (S::Stopping(StopWait::Finish), E::MergeConflict(_)) => {
                run.step = S::Stopping(StopWait::Abort);
                out.push(A::AbortIssue(issue));
            }
            (S::Working | S::ResolvingConflict, E::AgentStarted(_, provider)) => {
                run.provider = *provider;
            }
            (S::Working | S::ResolvingConflict, E::NoProviderAvailable(_)) => {
                run.step = S::Waiting;
                out.push(A::ScheduleRetry(issue));
                out.push(A::NotifyNoProvider(issue));
            }
            (S::Working | S::ResolvingConflict, E::ProviderFailed(_)) => {
                out.push(A::StartAgent {
                    issue,
                    from: run.provider.saturating_add(1),
                    conflict: run.resolving_conflict,
                });
            }
            (S::Working | S::ResolvingConflict, E::AgentFinished(_)) => {
                run.step = S::AwaitingFinish;
                // A resolved conflict merges next, before other runs move the base again.
                if std::mem::take(&mut run.resolving_conflict) {
                    self.finish_queue.push_front(issue);
                } else {
                    self.finish_queue.push_back(issue);
                }
            }
            (S::Finishing, E::MergeConflict(_)) if !run.conflict_retry_used => {
                run.step = S::ResolvingConflict;
                run.conflict_retry_used = true;
                run.resolving_conflict = true;
                out.push(A::ResolveConflict(issue));
            }
            // A failed preparation, or a second conflict: record a failure.
            (S::Preparing, E::PrepareFailed(_)) | (S::Finishing, E::MergeConflict(_)) => {
                run.step = S::Failing;
                out.push(A::FailIssue(issue));
            }
            _ => {}
        }
    }

    /// Lets the oldest waiting run finish when no run holds the integration lock.
    fn grant_lock(&mut self, out: &mut Vec<FleetAction>) {
        if self.runs.values().any(|run| run.step.holds_lock()) {
            return;
        }
        while let Some(issue) = self.finish_queue.pop_front() {
            if let Some(run) = self.runs.get_mut(&issue)
                && run.step == RunStep::AwaitingFinish
            {
                run.step = RunStep::Finishing;
                out.push(FleetAction::FinishIssue(issue));
                return;
            }
        }
    }

    fn lowest_free_slot(&self) -> u8 {
        (1..=MAX_PARALLEL)
            .find(|slot| self.runs.values().all(|run| run.slot != *slot))
            .unwrap_or(MAX_PARALLEL)
    }
}

impl Run {
    /// Starts a new provider round: back to working (or resolving the conflict it was on).
    const fn restart(&mut self, issue: u64) -> FleetAction {
        self.step = if self.resolving_conflict {
            RunStep::ResolvingConflict
        } else {
            RunStep::Working
        };
        self.provider = 0;
        FleetAction::StartAgent {
            issue,
            from: 0,
            conflict: self.resolving_conflict,
        }
    }
}

#[cfg(test)]
mod tests;
