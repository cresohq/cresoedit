//! One project's routines: loading and saving `routines.json`, edits from the view, and what is
//! due when the shared timer fires. Starting and following runs lives in [`super::runner`].

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use creso_pilot::PilotStore;
use creso_pilot::routine::next_run::DuePlan;
use creso_pilot::routine::{Routine, RunRecord, RunResult, earliest_next_run, settle_interrupted};
use gpui_kit::{Context, Task};
use jiff::tz::TimeZone;

use super::RoutinesHub;
use super::runner::ActiveRun;
use crate::agent_registry::runtime::StoreLoadState;
use crate::agent_registry::{AgentRegistry, SharedCliState};
use crate::app_state::SharedAgentProfiles;
use crate::pilot::save_queue::CoalescedSave;

/// Wait before looking again when a project's chats are still loading.
const STORE_WAIT_SECS: i64 = 5;

/// Whether due runs can start in a project.
enum Readiness {
    Ready,
    /// The project's chats or the first agent CLI check are still loading.
    Loading,
    /// Not open in a window and not pinned.
    Closed,
}

pub(crate) fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

pub(crate) struct RoutineProject {
    pub(crate) project: PathBuf,
    pub(crate) store: PilotStore,
    /// `None` until loaded from disk.
    pub(crate) routines: Option<Vec<Routine>>,
    pub(crate) error: Option<String>,
    /// Bumped on every visible change (cheap fingerprint for the Remote Companion).
    pub(crate) revision: u64,
    /// When this project next needs the shared timer (Unix seconds).
    pub(crate) next_wake: Option<i64>,
    saves: CoalescedSave<Vec<Routine>>,
    save_task: Option<Task<()>>,
    /// Runs in progress by routine id.
    pub(super) runs: HashMap<String, ActiveRun>,
}

impl RoutineProject {
    pub(crate) fn new(project: PathBuf) -> Self {
        let store = PilotStore::for_project(&project);
        Self {
            project,
            store,
            routines: None,
            error: None,
            revision: 0,
            next_wake: None,
            saves: CoalescedSave::new(),
            save_task: None,
            runs: HashMap::new(),
        }
    }

    /// Reads `routines.json` once. Runs cut off by quitting are marked stopped, then due runs
    /// (including one catch-up for missed times) start.
    pub(crate) fn load(&mut self, cx: &mut Context<'_, Self>) {
        let store = self.store.clone();
        let task = cx
            .background_executor()
            .spawn(async move { store.load_routines() });
        cx.spawn(async move |this, cx| {
            let loaded = task.await;
            let _ = this.update(cx, |project, cx| {
                let mut routines = match loaded {
                    Ok(routines) => routines,
                    Err(err) => {
                        // Stays unloaded, so no save can overwrite the file.
                        tracing::warn!(%err, "Could not read routines");
                        let path = project.store.routines_path();
                        project.error = Some(format!("Could not read {}: {err}", path.display()));
                        project.changed(cx);
                        return;
                    }
                };
                let settled = settle_interrupted(&mut routines, now_secs());
                project.routines = Some(routines);
                if settled {
                    project.save(cx);
                }
                project.changed(cx);
                project.run_due(cx);
            });
        })
        .detach();
    }

    /// Marks a visible change, recomputes when the timer is needed, and re-arms it.
    pub(crate) fn changed(&mut self, cx: &mut Context<'_, Self>) {
        self.revision = self.revision.wrapping_add(1);
        cx.notify();
        self.refresh_wake(cx);
    }

    /// Recomputes when this project next needs the timer and re-arms it.
    fn refresh_wake(&mut self, cx: &mut Context<'_, Self>) {
        self.next_wake = self
            .routines
            .as_deref()
            .and_then(|routines| earliest_next_run(routines, &TimeZone::system()));
        // Deferred: the hub reads every runner, this one included.
        cx.defer(RoutinesHub::reschedule);
    }

    /// Saves the routines (coalesced: at most one write at a time, the newest lands last).
    pub(crate) fn save(&mut self, cx: &Context<'_, Self>) {
        let Some(routines) = self.routines.clone() else {
            return;
        };
        if let Some(next) = self.saves.enqueue(routines) {
            self.start_save(next, cx);
        }
    }

    fn start_save(&mut self, routines: Vec<Routine>, cx: &Context<'_, Self>) {
        let store = self.store.clone();
        let task = cx
            .background_executor()
            .spawn(async move { store.save_routines(&routines) });
        self.save_task = Some(cx.spawn(async move |this, cx| {
            let saved = task.await;
            let _ = this.update(cx, |project, cx| {
                if let Err(err) = saved {
                    project.error = Some(err.to_string());
                    cx.notify();
                }
                if let Some(next) = project.saves.finish() {
                    project.start_save(next, cx);
                } else {
                    project.save_task = None;
                }
            });
        }));
    }

    pub(crate) fn routine(&self, id: &str) -> Option<&Routine> {
        self.routines.as_ref()?.iter().find(|r| r.id == id)
    }

    pub(super) fn routine_mut(&mut self, id: &str) -> Option<&mut Routine> {
        self.routines.as_mut()?.iter_mut().find(|r| r.id == id)
    }

    /// Adds a new routine or replaces the one with the same id (an edit). Either way the
    /// schedule counts from now, so an edit never catches up on earlier times.
    pub(crate) fn upsert(&mut self, mut routine: Routine, cx: &mut Context<'_, Self>) {
        let Some(routines) = self.routines.as_mut() else {
            return;
        };
        routine.reschedule_from(now_secs());
        if let Some(existing) = routines.iter_mut().find(|r| r.id == routine.id) {
            routine.history = std::mem::take(&mut existing.history);
            routine.scheduled_runs = existing.scheduled_runs;
            routine.created_at = existing.created_at;
            // Pausing and resuming are their own actions; an edit keeps the state.
            routine.paused = existing.paused;
            *existing = routine;
        } else {
            routines.push(routine);
        }
        self.save(cx);
        self.changed(cx);
    }

    /// Deletes a routine (its chats stay). A run in progress is stopped first.
    pub(crate) fn remove(&mut self, id: &str, cx: &mut Context<'_, Self>) {
        if self.routine(id).is_some_and(Routine::is_running) {
            self.stop_run(id, cx);
        }
        let Some(routines) = self.routines.as_mut() else {
            return;
        };
        routines.retain(|r| r.id != id);
        self.runs.remove(id);
        self.save(cx);
        self.changed(cx);
    }

    /// Pauses or resumes a routine. Resuming does not catch up on the paused time.
    pub(crate) fn set_paused(&mut self, id: &str, paused: bool, cx: &mut Context<'_, Self>) {
        let Some(routine) = self.routine_mut(id) else {
            return;
        };
        if routine.paused == paused {
            return;
        }
        routine.paused = paused;
        if !paused {
            routine.reschedule_from(now_secs());
        }
        self.save(cx);
        self.changed(cx);
    }

    /// Starts what is due at the current time and records skipped times.
    pub(crate) fn run_due(&mut self, cx: &mut Context<'_, Self>) {
        let Some(routines) = self.routines.as_ref() else {
            return;
        };
        let now = now_secs();
        let tz = TimeZone::system();
        let plans: Vec<(String, DuePlan)> = routines
            .iter()
            .map(|routine| (routine.id.clone(), routine.plan(&tz, now)))
            .filter(|(_, plan)| !matches!(plan, DuePlan::Wait(_)))
            .collect();
        if plans.is_empty() {
            // Nothing visible changed: only the timer is armed again.
            self.refresh_wake(cx);
            return;
        }
        // A due run needs its agent's install state.
        SharedCliState::ensure_detected(cx);
        match self.readiness(cx) {
            Readiness::Ready => {}
            Readiness::Loading => {
                // A run's chat joins the project's chat list, and its agent must be known to be
                // installed: wait until both are loaded (right after launch).
                self.next_wake = Some(now + STORE_WAIT_SECS);
                cx.defer(RoutinesHub::reschedule);
                return;
            }
            Readiness::Closed => {
                // No window or pin keeps the project open: its routines wait (and catch up)
                // until it opens again, without waking the timer meanwhile.
                self.next_wake = None;
                cx.defer(RoutinesHub::reschedule);
                return;
            }
        }
        for (id, plan) in plans {
            self.apply_plan(&id, plan, now, cx);
        }
        self.save(cx);
        self.changed(cx);
    }

    fn apply_plan(&mut self, id: &str, plan: DuePlan, now: i64, cx: &mut Context<'_, Self>) {
        let Some(routine) = self.routine_mut(id) else {
            return;
        };
        match plan {
            DuePlan::Wait(_) => {}
            DuePlan::SkipMissed { due, missed } => {
                routine.done_until = due;
                let detail = if missed == 1 {
                    String::from("Missed while CresoEdit was closed or the computer slept")
                } else {
                    format!(
                        "Missed {missed} times while CresoEdit was closed or the computer slept"
                    )
                };
                routine.push_run(RunRecord::skipped(now, true, detail));
            }
            DuePlan::Run { due, missed } => {
                routine.done_until = due;
                if routine.is_running() {
                    // Not recorded: the run in progress stays the newest entry, and the time
                    // does not count toward "ends after N runs".
                    tracing::info!(id, "Routine still running at its next time; skipped");
                    return;
                }
                routine.scheduled_runs = routine.scheduled_runs.saturating_add(1);
                if missed > 0 {
                    tracing::info!(id, missed, "Routine catches up on missed runs once");
                }
                self.start_run(id, true, cx);
            }
        }
    }

    /// Whether the agent registry has this project's chats and the agent CLIs were checked.
    fn readiness(&self, cx: &gpui_kit::App) -> Readiness {
        let runtime = cx
            .try_global::<AgentRegistry>()
            .and_then(|registry| registry.workspace(&self.project));
        // Unknown until the first check finishes; a run before it would find no agent installed.
        let clis_checked = match (
            cx.try_global::<SharedCliState>(),
            cx.try_global::<SharedAgentProfiles>(),
        ) {
            (Some(cli), Some(profiles)) => cli.enabled_known(&profiles.config),
            _ => false,
        };
        match runtime {
            None => Readiness::Closed,
            Some(rt) if rt.load_state == StoreLoadState::Loaded && clis_checked => Readiness::Ready,
            Some(_) => Readiness::Loading,
        }
    }

    /// Routines were turned off: runs in progress are stopped like with Stop (the agent's turn
    /// is cancelled and the chat stays as an ordinary chat), recorded as stopped, and the
    /// routines are saved one last time.
    pub(crate) fn shut_down(&mut self, cx: &mut Context<'_, Self>) {
        self.cancel_run_chats(cx);
        self.runs.clear();
        let Some(routines) = self.routines.as_mut() else {
            return;
        };
        let now = now_secs();
        let mut changed = false;
        for run in routines.iter_mut().filter_map(Routine::running_mut) {
            run.result = RunResult::Stopped;
            run.detail = String::from("Routines were turned off");
            run.finished_at = Some(now);
            changed = true;
        }
        if changed {
            let store = self.store.clone();
            let routines = routines.clone();
            // Not tied to this runner, which is dropped right away.
            cx.background_executor()
                .spawn(async move {
                    if let Err(err) = store.save_routines(&routines) {
                        tracing::warn!(%err, "Could not save routines");
                    }
                })
                .detach();
        }
        self.next_wake = None;
    }
}
