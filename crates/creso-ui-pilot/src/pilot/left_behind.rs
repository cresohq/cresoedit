//! Issues a CresoEdit was working on when it ended (a crash, a kill, or quitting mid-run).
//!
//! While issues run, this process keeps a record of them on disk ([`creso_pilot::RunJournal`]).
//! The next start lists what an ended process left in its record; that takes no GitHub request.
//! Only a click puts an issue back in the queue, after checking that the issue is still labeled
//! by that run and not by another machine or a chat.

use std::collections::BTreeSet;
use std::sync::Arc;

use creso_github::GhCli;
use creso_pilot::{
    ActiveRun, LEFT_BEHIND_REASON, PilotStore, QueueEntry, ReturnPlan, RunJournal, StoppedRun,
    WORKING_LABEL, plan_return, stop_resume_point,
};
use gpui_kit::Context;

use super::ops;
use super::project::{CurrentRun, PilotProject};

/// The record of this process's runs, and what earlier processes left behind.
#[derive(Debug)]
pub(crate) struct LeftBehind {
    journal: Arc<RunJournal>,
    /// The runs as last handed to `journal`, and the version of that snapshot.
    recorded: Vec<ActiveRun>,
    version: u64,
    /// Issues earlier processes left behind, oldest first.
    pub(super) issues: Vec<ActiveRun>,
    /// Issues being put back right now.
    pub(super) returning: BTreeSet<u64>,
    /// An issue was put back while the queue was loading: load it once more.
    pub(super) reload_queue: bool,
}

/// A snapshot of the runs that still has to be written (blocking).
pub(super) struct RunRecord {
    journal: Arc<RunJournal>,
    version: u64,
    runs: Vec<ActiveRun>,
}

impl RunRecord {
    pub(super) fn write(self) {
        if let Err(err) = self.journal.save(self.version, self.runs) {
            tracing::warn!(%err, "Could not record the running Pilot issues");
        }
    }
}

impl LeftBehind {
    pub(super) fn new(store: &PilotStore) -> Self {
        Self {
            journal: Arc::new(RunJournal::new(store)),
            recorded: Vec::new(),
            version: 0,
            issues: Vec::new(),
            returning: BTreeSet::new(),
            reload_queue: false,
        }
    }

    pub(super) fn journal(&self) -> Arc<RunJournal> {
        Arc::clone(&self.journal)
    }

    /// The snapshot to write when `runs` differ from the recorded ones. Free while nothing runs.
    fn next_record<'a>(
        &mut self,
        runs: impl ExactSizeIterator<Item = &'a CurrentRun>,
    ) -> Option<RunRecord> {
        if runs.len() == 0 && self.recorded.is_empty() {
            return None;
        }
        let runs: Vec<ActiveRun> = runs.map(active_run).collect();
        if runs == self.recorded {
            return None;
        }
        self.recorded.clone_from(&runs);
        self.version += 1;
        Some(RunRecord {
            journal: self.journal(),
            version: self.version,
            runs,
        })
    }

    /// Takes the issues that are in `queue` again: someone put the pickup label back.
    fn take_queued(&mut self, queue: &[QueueEntry]) -> Vec<ActiveRun> {
        self.issues
            .extract_if(.., |run| {
                queue.iter().any(|entry| entry.issue.number == run.issue)
            })
            .collect()
    }
}

/// What is recorded about `run`: enough to list it and to continue its chat.
fn active_run(run: &CurrentRun) -> ActiveRun {
    ActiveRun {
        issue: run.issue.number,
        title: run.issue.title.clone(),
        url: run.issue.url.clone(),
        started_at: run.started_at,
        // Kept by the journal, which learns it while the issue is prepared.
        labeling: None,
        resume: stop_resume_point(&StoppedRun {
            reason: LEFT_BEHIND_REASON,
            chat_id: run.chat_id.as_deref(),
            limited_chats: &run.limited_chats,
            interrupted: run.interrupted.is_some(),
            resume: run.retry.as_ref(),
        }),
    }
}

impl PilotProject {
    /// The record to write because the runs changed, if they did.
    pub(super) fn next_run_record(&mut self) -> Option<RunRecord> {
        self.left_behind.next_record(self.runs.values())
    }

    /// Records the runs in the background when they changed.
    pub(super) fn record_runs(&mut self, cx: &Context<'_, Self>) {
        if let Some(record) = self.next_run_record() {
            cx.background_executor()
                .spawn(async move { record.write() })
                .detach();
        }
    }

    /// Issues left behind that `queue` lists again continue their run and are no longer offered.
    pub(super) fn settle_left_behind(&mut self, queue: &[QueueEntry], cx: &Context<'_, Self>) {
        for run in self.left_behind.take_queued(queue) {
            self.continue_left_behind(run, cx);
        }
    }

    /// The next Play continues `run` in its chat, worktree, and branch.
    fn continue_left_behind(&mut self, run: ActiveRun, cx: &Context<'_, Self>) {
        self.forget_left_behind(run.issue, cx);
        if let Some(resume) = run.resume {
            self.retries.entry(run.issue).or_insert(resume);
            self.save_retries(cx);
        }
    }

    fn forget_left_behind(&self, issue: u64, cx: &Context<'_, Self>) {
        let store = self.store.clone();
        cx.background_executor()
            .spawn(async move {
                if let Err(err) = store.forget_left_behind(issue) {
                    tracing::warn!(%err, issue, "Could not update the record of an ended Pilot run");
                }
            })
            .detach();
    }

    /// Puts an issue that was left behind back in the queue.
    pub(super) fn return_left_behind(&mut self, issue: u64, cx: &mut Context<'_, Self>) {
        let Some(run) = self
            .left_behind
            .issues
            .iter()
            .find(|run| run.issue == issue)
            .cloned()
        else {
            return;
        };
        let Some(gh) = self.gh(cx) else {
            self.error = Some(String::from("The GitHub CLI (gh) is not ready."));
            self.changed(cx);
            return;
        };
        if !self.left_behind.returning.insert(issue) {
            return;
        }
        let pickup = self
            .settings
            .as_ref()
            .map_or_else(String::new, |s| s.pickup_label().to_owned());
        let label = pickup.clone();
        let task = cx
            .background_executor()
            .spawn(async move { give_back(&gh, &run, &label) });
        cx.spawn(async move |this, cx| {
            let outcome = task.await;
            let _ = this.update(cx, |pilot, cx| {
                pilot.left_behind.returning.remove(&issue);
                pilot.on_returned(issue, outcome, &pickup, cx);
            });
        })
        .detach();
        self.changed(cx);
    }

    fn on_returned(
        &mut self,
        issue: u64,
        outcome: Result<ReturnPlan, String>,
        pickup: &str,
        cx: &mut Context<'_, Self>,
    ) {
        let plan = match outcome {
            Ok(plan) => plan,
            Err(err) => {
                self.error = Some(format!("Could not put #{issue} back in the queue: {err}"));
                self.changed(cx);
                return;
            }
        };
        self.error = refusal(plan, issue, pickup);
        // Still offered while it is unclear whose the label is. Gone already when a queue load
        // saw the pickup label first.
        let index = self
            .left_behind
            .issues
            .iter()
            .position(|run| run.issue == issue && plan != ReturnPlan::Unknown);
        if let Some(index) = index {
            let run = self.left_behind.issues.remove(index);
            if plan == ReturnPlan::Requeue {
                self.continue_left_behind(run, cx);
            } else {
                self.forget_left_behind(issue, cx);
            }
        }
        if plan == ReturnPlan::Requeue {
            // A load that is running may have read the labels before they changed.
            self.left_behind.reload_queue = self.queue_loading;
            self.refresh_queue(cx);
        }
        self.changed(cx);
    }
}

/// Why the issue's labels were left alone, or `None` when it was queued.
fn refusal(plan: ReturnPlan, issue: u64, pickup: &str) -> Option<String> {
    match plan {
        ReturnPlan::Requeue => None,
        ReturnPlan::Settled => Some(format!(
            "#{issue} is closed or no longer labeled {WORKING_LABEL}, so its labels were left alone."
        )),
        ReturnPlan::TakenOver => Some(format!(
            "#{issue} was labeled {WORKING_LABEL} again since, so another machine or chat works on it. Its labels were left alone."
        )),
        ReturnPlan::Unknown => Some(format!(
            "CresoEdit cannot tell whether another machine or chat works on #{issue}, so its labels were left alone. If nobody does, replace {WORKING_LABEL} with {pickup} on GitHub and press Refresh."
        )),
    }
}

/// Replaces the working label with `pickup` when the issue is still labeled by `run` (blocking).
fn give_back(gh: &GhCli, run: &ActiveRun, pickup: &str) -> Result<ReturnPlan, String> {
    let issue = gh.issue(run.issue).map_err(|err| err.to_string())?;
    let labeling = gh
        .labeling(run.issue, &issue.url, WORKING_LABEL)
        .map_err(|err| err.to_string())?;
    let plan = plan_return(run, &issue, labeling.as_deref());
    if plan == ReturnPlan::Requeue {
        ops::requeue_stopped(gh, run.issue, pickup).map_err(|err| err.to_string())?;
    }
    Ok(plan)
}

#[cfg(test)]
mod tests;
