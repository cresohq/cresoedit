//! Routines: saved prompts an agent runs again and again on a schedule, each run in a new chat.
//!
//! This module holds everything without UI: the repeat rule and its words ([`schedule`]), the
//! next run across time zones and daylight saving, missed runs ([`next_run`]), provider order
//! and run results ([`run`]), and per-project storage (`routines.json` in the project's Pilot
//! folder). The UI owns the one timer and starts the chats.

pub mod agent_input;
pub mod calendar;
pub mod next_run;
pub mod run;
pub mod schedule;
mod store;

use creso_agents::ProviderId;
use jiff::tz::TimeZone;
use serde::{Deserialize, Serialize};

use crate::settings::PilotProvider;
use next_run::DuePlan;
use schedule::Schedule;

/// Runs kept in a routine's history.
pub const MAX_HISTORY: usize = 20;

/// Where a routine's agent works.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoutineFolder {
    /// The project folder itself.
    #[default]
    Project,
    /// A fresh worktree from the latest base branch, like a Pilot issue.
    Worktree,
}

impl RoutineFolder {
    /// Form label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Project => "Project folder",
            Self::Worktree => "Own worktree",
        }
    }
}

/// How a run ended (or that it still runs).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunResult {
    /// The agent is working.
    Running,
    /// The agent finished its turn.
    Done,
    /// The run could not start or the agent failed.
    Failed,
    /// Not run: every provider was exhausted, the previous run still ran, or the time was
    /// missed while CresoEdit was closed.
    Skipped,
    /// Stopped by the user or by quitting CresoEdit.
    Stopped,
}

impl RunResult {
    /// Label for lists.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Running => "Running",
            Self::Done => "Done",
            Self::Failed => "Failed",
            Self::Skipped => "Skipped",
            Self::Stopped => "Stopped",
        }
    }
}

/// One run of a routine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunRecord {
    /// Unix seconds when the run started (or was skipped).
    pub started_at: i64,
    /// Started by the schedule (`false` = "Run now").
    pub scheduled: bool,
    /// Outcome.
    pub result: RunResult,
    /// Chats of the run, oldest first (a provider fallback adds one).
    #[serde(default)]
    pub chat_ids: Vec<String>,
    /// Provider of the newest chat.
    #[serde(default)]
    pub provider: Option<ProviderId>,
    /// Short explanation (failure reason, why it was skipped).
    #[serde(default)]
    pub detail: String,
    /// Unix seconds when the run ended.
    #[serde(default)]
    pub finished_at: Option<i64>,
}

impl RunRecord {
    /// A run that starts now.
    pub const fn started(now: i64, scheduled: bool) -> Self {
        Self {
            started_at: now,
            scheduled,
            result: RunResult::Running,
            chat_ids: Vec::new(),
            provider: None,
            detail: String::new(),
            finished_at: None,
        }
    }

    /// A run that was skipped at `now` because of `detail`.
    pub const fn skipped(now: i64, scheduled: bool, detail: String) -> Self {
        Self {
            started_at: now,
            scheduled,
            result: RunResult::Skipped,
            chat_ids: Vec::new(),
            provider: None,
            detail,
            finished_at: Some(now),
        }
    }
}

const fn default_true() -> bool {
    true
}

/// A saved prompt with its schedule and run settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Routine {
    /// Stable id (also names the routine's worktree).
    pub id: String,
    /// Name shown in lists and chat titles.
    pub name: String,
    /// Prompt each run sends.
    pub prompt: String,
    /// When it runs.
    pub schedule: Schedule,
    /// Provider, account, model, and thinking level.
    pub provider: PilotProvider,
    /// Project folder or own worktree.
    #[serde(default)]
    pub folder: RoutineFolder,
    /// Run once after missed times (on by default).
    #[serde(default = "default_true")]
    pub catch_up: bool,
    /// Paused routines do not run on schedule.
    #[serde(default)]
    pub paused: bool,
    /// Unix seconds when the routine was created.
    pub created_at: i64,
    /// Scheduled times up to this instant (Unix seconds) are handled.
    pub done_until: i64,
    /// Scheduled runs so far (for "ends after N runs").
    #[serde(default)]
    pub scheduled_runs: u32,
    /// Recent runs, oldest first.
    #[serde(default)]
    pub history: Vec<RunRecord>,
}

impl Routine {
    /// Next scheduled run, `None` while paused or after the routine ended.
    pub fn next_run(&self, tz: &TimeZone) -> Option<i64> {
        if self.paused {
            return None;
        }
        next_run::next_run(&self.schedule, tz, self.done_until, self.scheduled_runs)
    }

    /// What to do with the routine at `now` (see [`next_run::plan_due`]).
    pub fn plan(&self, tz: &TimeZone, now: i64) -> DuePlan {
        if self.paused {
            return DuePlan::Wait(None);
        }
        next_run::plan_due(
            &self.schedule,
            tz,
            self.done_until,
            now,
            self.scheduled_runs,
            self.catch_up,
        )
    }

    /// Newest run.
    pub fn last_run(&self) -> Option<&RunRecord> {
        self.history.last()
    }

    /// `true` while a run is in progress.
    pub fn is_running(&self) -> bool {
        self.last_run()
            .is_some_and(|run| run.result == RunResult::Running)
    }

    /// Adds a run, keeping the newest [`MAX_HISTORY`].
    pub fn push_run(&mut self, run: RunRecord) {
        self.history.push(run);
        let excess = self.history.len().saturating_sub(MAX_HISTORY);
        self.history.drain(..excess);
    }

    /// The run in progress, if any.
    pub fn running_mut(&mut self) -> Option<&mut RunRecord> {
        self.history
            .last_mut()
            .filter(|run| run.result == RunResult::Running)
    }

    /// Marks the schedule as handled up to `now`, so an edit or a resume does not catch up on
    /// times before it.
    pub const fn reschedule_from(&mut self, now: i64) {
        self.done_until = now;
    }

    /// The newest chat of the kept runs, when its run was stopped or cut off. Its agent may
    /// have gone on without the editor.
    pub fn interrupted_chat(&self) -> Option<&str> {
        let mut runs = self.history.iter().rev();
        let run = runs.find(|run| !run.chat_ids.is_empty())?;
        let chat_id = run.chat_ids.last().map(String::as_str);
        chat_id.filter(|_| run.result == RunResult::Stopped)
    }

    /// Chats of all kept runs, newest first.
    pub fn chat_ids(&self) -> impl Iterator<Item = &str> {
        self.history
            .iter()
            .rev()
            .flat_map(|run| run.chat_ids.iter().rev())
            .map(String::as_str)
    }
}

/// Earliest next run among `routines` (paused and ended ones do not count).
pub fn earliest_next_run(routines: &[Routine], tz: &TimeZone) -> Option<i64> {
    routines
        .iter()
        .filter_map(|routine| routine.next_run(tz))
        .min()
}

/// Runs still marked as running when CresoEdit starts were cut off when it closed: marks them
/// stopped. Returns `true` when something changed.
pub fn settle_interrupted(routines: &mut [Routine], now: i64) -> bool {
    let mut changed = false;
    for run in routines.iter_mut().filter_map(Routine::running_mut) {
        run.result = RunResult::Stopped;
        run.detail = String::from(
            "CresoEdit closed during the run; its agent may have finished in the chat",
        );
        run.finished_at = Some(now);
        changed = true;
    }
    changed
}

/// A new routine id based on `now_ms`, unique among `existing`.
pub fn new_routine_id<'a>(now_ms: u128, existing: impl IntoIterator<Item = &'a str>) -> String {
    let taken: Vec<&str> = existing.into_iter().collect();
    let mut candidate = now_ms;
    loop {
        let id = format!("r{candidate:x}");
        if !taken.contains(&id.as_str()) {
            return id;
        }
        candidate = candidate.wrapping_add(1);
    }
}

#[cfg(test)]
mod tests;
