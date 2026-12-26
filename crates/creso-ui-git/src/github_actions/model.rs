//! GPUI-free state of the Actions view: runs, the selected run and job log, the operation in
//! flight with its confirmation, the dispatch form, stale-reply guards, and live refresh.

#[cfg(test)]
mod tests;

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use creso_github::{
    DispatchRequest, RunConclusion, RunDetail, RunLog, RunOperation, RunStatus, Workflow,
    WorkflowInput, WorkflowRun,
};

use crate::pull_requests::model::{Loadable, Tone};

/// Live refresh interval while a shown run is queued or running.
pub(crate) const ACTIVE_INTERVAL: Duration = Duration::from_secs(10);
/// Live refresh interval while every shown run has finished.
pub(crate) const IDLE_INTERVAL: Duration = Duration::from_secs(60);

/// The runs of one repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RunList {
    /// `owner/name` the runs belong to; every request names it.
    pub(crate) repo: Arc<str>,
    pub(crate) runs: Arc<[WorkflowRun]>,
}

/// Result line under the run header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Notice {
    pub(crate) ok: bool,
    pub(crate) text: String,
}

/// A loaded log, shared with the view without copying its text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ShownLog {
    pub(crate) text: Arc<str>,
    pub(crate) lines: usize,
    pub(crate) truncated: bool,
}

impl From<RunLog> for ShownLog {
    fn from(log: RunLog) -> Self {
        Self {
            text: log.text.into(),
            lines: log.lines,
            truncated: log.truncated,
        }
    }
}

/// The job whose log is shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LogPane {
    pub(crate) job_id: u64,
    pub(crate) job_name: String,
    /// Only the failed steps (`--log-failed`).
    pub(crate) failed_only: bool,
    pub(crate) content: Loadable<ShownLog>,
}

/// A request waiting for the user to confirm it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Confirm {
    Operation {
        operation: RunOperation,
        repo: Arc<str>,
        run: WorkflowRun,
    },
    Dispatch {
        repo: Arc<str>,
        workflow: Workflow,
        request: DispatchRequest,
    },
}

impl Confirm {
    /// The question naming the repository and target.
    pub(crate) fn question(&self) -> String {
        match self {
            Self::Operation {
                operation,
                repo,
                run,
            } => operation_question(*operation, repo, run),
            Self::Dispatch {
                repo,
                workflow,
                request,
            } => dispatch_question(repo, workflow, request),
        }
    }
}

/// "Cancel CI run #42 (attempt 1, push on main @ 0123456) in o/r?"
fn operation_question(operation: RunOperation, repo: &str, run: &WorkflowRun) -> String {
    let run = tr!(
        "git.github_actions.run",
        workflow = run.workflow_name,
        number = run.number,
        attempt = run.attempt,
        event = run.event,
        branch = run.branch,
        sha = run.short_sha()
    );
    match operation {
        RunOperation::RerunFailed => tr!("git.github_actions.ask_rerun_failed", run, repo),
        RunOperation::RerunAll => tr!("git.github_actions.ask_rerun_all", run, repo),
        RunOperation::Cancel => tr!("git.github_actions.ask_cancel", run, repo),
    }
}

/// Result line after GitHub accepted the request.
pub(crate) fn operation_requested(operation: RunOperation, number: u64) -> String {
    match operation {
        RunOperation::RerunFailed => tr!("git.github_actions.requested_rerun_failed", number),
        RunOperation::RerunAll => tr!("git.github_actions.requested_rerun_all", number),
        RunOperation::Cancel => tr!("git.github_actions.requested_cancel", number),
    }
}

/// "Run workflow CI (.github/workflows/ci.yml) on main in o/r with channel=beta?"
pub(crate) fn dispatch_question(
    repo: &str,
    workflow: &Workflow,
    request: &DispatchRequest,
) -> String {
    let inputs = if request.inputs.is_empty() {
        String::new()
    } else {
        let pairs: Vec<String> = request
            .inputs
            .iter()
            .map(|(name, value)| format!("{name}={value}"))
            .collect();
        tr!("git.github_actions.with", pairs = pairs.join(", "))
    };
    tr!(
        "git.github_actions.run_workflow_on_in",
        workflow = workflow.name,
        path = workflow.path,
        git_ref = request.git_ref,
        repo,
        inputs
    )
}

/// The "Run workflow" form.
#[derive(Debug, Clone, Default)]
pub(crate) struct DispatchModel {
    pub(crate) workflows: Loadable<Arc<[Workflow]>>,
    pub(crate) selected: Option<u64>,
    /// Inputs of the selected workflow; `Ready(None)` when it has no `workflow_dispatch`.
    pub(crate) inputs: Loadable<Option<Arc<[WorkflowInput]>>>,
    /// The ref the inputs were read at (empty: the default branch).
    pub(crate) inputs_ref: String,
    pub(crate) error: Option<String>,
}

impl DispatchModel {
    /// The selected workflow.
    pub(crate) fn selected_workflow(&self) -> Option<&Workflow> {
        let id = self.selected?;
        self.workflows
            .ready()?
            .iter()
            .find(|workflow| workflow.id == id)
    }

    /// Workflows that can be dispatched at all (active ones in the repository, without
    /// GitHub's own dynamic workflows).
    pub(crate) fn active_workflows(&self) -> Vec<Workflow> {
        self.workflows.ready().map_or_else(Vec::new, |all| {
            all.iter()
                .filter(|w| w.is_dispatchable())
                .cloned()
                .collect()
        })
    }
}

/// Request tokens; a reply is applied only while its token is current.
#[derive(Debug, Default)]
struct Tokens {
    next: u64,
    list: u64,
    detail: u64,
    log: u64,
    workflows: u64,
    inputs: u64,
    /// The operation or dispatch in flight.
    operation: u64,
}

impl Tokens {
    const fn issue(&mut self) -> u64 {
        self.next += 1;
        self.next
    }
}

/// Everything the Actions view shows.
#[derive(Debug, Default)]
pub(crate) struct ActionsModel {
    pub(crate) runs: Loadable<RunList>,
    pub(crate) selected: Option<u64>,
    pub(crate) detail: Loadable<Arc<RunDetail>>,
    pub(crate) log: Option<LogPane>,
    /// Label of the request in flight (one at a time).
    pub(crate) busy: Option<&'static str>,
    pub(crate) notice: Option<Notice>,
    pub(crate) confirm: Option<Confirm>,
    pub(crate) dispatch: Option<DispatchModel>,
    /// Operations GitHub accepted, per run attempt: not offered again until the run changes.
    submitted: HashSet<(u64, u64, RunOperation)>,
    tokens: Tokens,
}

impl ActionsModel {
    /// Forgets everything (another repository). Replies to earlier requests are dropped.
    pub(crate) fn reset(&mut self) {
        let tokens = std::mem::take(&mut self.tokens);
        *self = Self {
            tokens: Tokens {
                next: tokens.next,
                ..Tokens::default()
            },
            ..Self::default()
        };
    }

    /// Drops pending replies (requests were cancelled) and puts loading values back to idle.
    /// Operations keep their token: they are never cancelled and their result still lands.
    pub(crate) fn invalidate_loads(&mut self) {
        self.tokens = Tokens {
            next: self.tokens.next,
            operation: self.tokens.operation,
            ..Tokens::default()
        };
        if self.runs.is_loading() {
            self.runs = Loadable::Idle;
        }
        if self.detail.is_loading() {
            self.detail = Loadable::Idle;
        }
        if let Some(log) = &mut self.log
            && log.content.is_loading()
        {
            log.content = Loadable::Idle;
        }
        // A form whose workflows never arrived closes; a workflow whose inputs never arrived
        // is picked again by the user.
        if self
            .dispatch
            .as_ref()
            .is_some_and(|dispatch| dispatch.workflows.is_loading())
        {
            self.close_dispatch();
        } else if let Some(dispatch) = &mut self.dispatch
            && dispatch.inputs.is_loading()
        {
            dispatch.selected = None;
            dispatch.inputs = Loadable::Idle;
        }
    }

    /// The repository of the loaded runs.
    pub(crate) fn repo(&self) -> Option<Arc<str>> {
        self.runs.ready().map(|list| list.repo.clone())
    }

    /// `true` while the run list loads.
    pub(crate) const fn list_in_flight(&self) -> bool {
        self.tokens.list != 0
    }

    /// Starts a list refresh. Returns its token and whether the view changed (it shows
    /// "Loading" only while no list is on screen).
    pub(crate) fn begin_list(&mut self) -> (u64, bool) {
        let changed = self.runs.ready().is_none() && !self.runs.is_loading();
        if self.runs.ready().is_none() {
            self.runs = Loadable::Loading;
        }
        self.tokens.list = self.tokens.issue();
        (self.tokens.list, changed)
    }

    /// Applies a list reply. Returns `true` when something visible changed.
    pub(crate) fn apply_list(&mut self, token: u64, result: Result<RunList, String>) -> bool {
        if token != self.tokens.list {
            return false;
        }
        self.tokens.list = 0;
        let next = match result {
            Ok(list) => Loadable::Ready(list),
            Err(err) => Loadable::Failed(err),
        };
        if self.runs == next {
            return false;
        }
        self.runs = next;
        true
    }

    /// Selects a run and returns the token to load its detail with.
    pub(crate) fn select(&mut self, id: u64) -> u64 {
        if self.selected != Some(id) {
            self.notice = None;
            self.confirm = None;
            self.log = None;
            self.detail = Loadable::Loading;
        } else if self.detail.ready().is_none() {
            self.detail = Loadable::Loading;
        }
        self.selected = Some(id);
        self.tokens.detail = self.tokens.issue();
        self.tokens.detail
    }

    /// Back to the list.
    pub(crate) fn deselect(&mut self) {
        self.selected = None;
        self.detail = Loadable::Idle;
        self.log = None;
        self.notice = None;
        self.confirm = None;
        self.tokens.detail = 0;
        self.tokens.log = 0;
    }

    /// Applies a detail reply. Returns `true` when something visible changed.
    pub(crate) fn apply_detail(&mut self, token: u64, result: Result<RunDetail, String>) -> bool {
        if token != self.tokens.detail {
            return false;
        }
        self.tokens.detail = 0;
        let next = match result {
            Ok(detail) => {
                if self.detail.ready().is_some_and(|old| **old == detail) {
                    return false;
                }
                Loadable::Ready(Arc::new(detail))
            }
            Err(err) => Loadable::Failed(err),
        };
        self.detail = next;
        true
    }

    /// The selected run, from the detail or the list.
    pub(crate) fn selected_run(&self) -> Option<&WorkflowRun> {
        let id = self.selected?;
        self.detail
            .ready()
            .map(|detail| &detail.run)
            .filter(|run| run.id == id)
            .or_else(|| self.runs.ready()?.runs.iter().find(|run| run.id == id))
    }

    /// Opens a job's log and returns the token to load it with.
    pub(crate) fn open_log(&mut self, job_id: u64, job_name: String, failed_only: bool) -> u64 {
        self.log = Some(LogPane {
            job_id,
            job_name,
            failed_only,
            content: Loadable::Loading,
        });
        self.tokens.log = self.tokens.issue();
        self.tokens.log
    }

    /// Applies a log reply.
    pub(crate) fn apply_log(&mut self, token: u64, result: Result<RunLog, String>) -> bool {
        if token != self.tokens.log {
            return false;
        }
        self.tokens.log = 0;
        let Some(pane) = &mut self.log else {
            return false;
        };
        pane.content = match result {
            Ok(log) => Loadable::Ready(ShownLog::from(log)),
            Err(err) => Loadable::Failed(err),
        };
        true
    }

    /// Closes the log pane.
    pub(crate) fn close_log(&mut self) {
        self.log = None;
        self.tokens.log = 0;
    }

    /// `true` when `operation` can be requested for the selected run right now.
    pub(crate) fn can_request(&self, operation: RunOperation) -> bool {
        self.busy.is_none()
            && self.repo().is_some()
            && self.selected_run().is_some_and(|run| {
                operation.is_eligible(run)
                    && !self.submitted.contains(&(run.id, run.attempt, operation))
            })
    }

    /// Asks for confirmation of `operation` on the selected run.
    pub(crate) fn request(&mut self, operation: RunOperation) -> bool {
        if !self.can_request(operation) {
            return false;
        }
        let (Some(repo), Some(run)) = (self.repo(), self.selected_run().cloned()) else {
            return false;
        };
        self.notice = None;
        self.confirm = Some(Confirm::Operation {
            operation,
            repo,
            run,
        });
        true
    }

    /// Asks for confirmation of a dispatch.
    pub(crate) fn request_dispatch(
        &mut self,
        workflow: Workflow,
        request: DispatchRequest,
    ) -> bool {
        let Some(repo) = self.repo() else {
            return false;
        };
        if self.busy.is_some() {
            return false;
        }
        if let Some(dispatch) = &mut self.dispatch {
            dispatch.error = None;
        }
        self.confirm = Some(Confirm::Dispatch {
            repo,
            workflow,
            request,
        });
        true
    }

    /// Takes the confirmed request, marks it as running, and returns it with the token its
    /// result must carry. `None` when nothing waits, a request already runs (duplicate clicks),
    /// or the run changed since the question was asked (then a notice says so).
    pub(crate) fn confirm(&mut self) -> Option<(Confirm, u64)> {
        if self.busy.is_some() {
            return None;
        }
        let confirm = self.confirm.take()?;
        if let Confirm::Operation { operation, run, .. } = &confirm {
            let current = self.selected_run().filter(|current| current.id == run.id);
            let still_valid = current.is_some_and(|current| {
                current.attempt == run.attempt && operation.is_eligible(current)
            });
            if !still_valid || self.submitted.contains(&(run.id, run.attempt, *operation)) {
                self.notice = Some(Notice {
                    ok: false,
                    text: String::from(tr!("git.github_actions.the_run_changed_since_you_were")),
                });
                return None;
            }
        }
        self.busy = Some(match &confirm {
            Confirm::Operation { operation, .. } => creso_i18n::library_text(operation.progress()),
            Confirm::Dispatch { .. } => tr!("git.github_actions.starting_the_workflow"),
        });
        self.tokens.operation = self.tokens.issue();
        Some((confirm, self.tokens.operation))
    }

    /// Drops the waiting confirmation.
    pub(crate) fn cancel_confirm(&mut self) {
        self.confirm = None;
    }

    /// Ends an operation. Accepted operations are not offered again for that run attempt.
    /// Returns `false` (and changes nothing) for a result of an earlier repository.
    pub(crate) fn finish_operation(
        &mut self,
        token: u64,
        operation: RunOperation,
        run: &WorkflowRun,
        result: Result<String, String>,
    ) -> bool {
        if token != self.tokens.operation {
            return false;
        }
        self.tokens.operation = 0;
        self.busy = None;
        if result.is_ok() {
            self.submitted.insert((run.id, run.attempt, operation));
        }
        self.notice = Some(notice(result));
        true
    }

    /// Ends a dispatch; success closes the form. Returns `false` for a result of an earlier
    /// repository.
    pub(crate) fn finish_dispatch(&mut self, token: u64, result: Result<String, String>) -> bool {
        if token != self.tokens.operation {
            return false;
        }
        self.tokens.operation = 0;
        self.busy = None;
        match result {
            Ok(text) => {
                self.dispatch = None;
                self.notice = Some(Notice { ok: true, text });
            }
            Err(err) => {
                if let Some(dispatch) = &mut self.dispatch {
                    dispatch.error = Some(err);
                }
            }
        }
        true
    }

    /// Opens the dispatch form and returns the token to load the workflows with.
    pub(crate) fn open_dispatch(&mut self) -> u64 {
        self.confirm = None;
        self.notice = None;
        self.dispatch = Some(DispatchModel {
            workflows: Loadable::Loading,
            ..DispatchModel::default()
        });
        self.tokens.workflows = self.tokens.issue();
        self.tokens.workflows
    }

    /// Closes the dispatch form.
    pub(crate) fn close_dispatch(&mut self) {
        self.dispatch = None;
        if matches!(self.confirm, Some(Confirm::Dispatch { .. })) {
            self.confirm = None;
        }
        self.tokens.workflows = 0;
        self.tokens.inputs = 0;
    }

    /// Applies the workflow list.
    pub(crate) fn apply_workflows(
        &mut self,
        token: u64,
        result: Result<Vec<Workflow>, String>,
    ) -> bool {
        if token != self.tokens.workflows {
            return false;
        }
        self.tokens.workflows = 0;
        let Some(dispatch) = &mut self.dispatch else {
            return false;
        };
        dispatch.workflows = match result {
            Ok(list) => Loadable::Ready(list.into()),
            Err(err) => Loadable::Failed(err),
        };
        true
    }

    /// Selects a workflow and returns the token to load its inputs at `git_ref` with.
    pub(crate) fn select_workflow(&mut self, id: u64, git_ref: &str) -> Option<u64> {
        let dispatch = self.dispatch.as_mut()?;
        dispatch.selected = Some(id);
        git_ref.clone_into(&mut dispatch.inputs_ref);
        dispatch.inputs = Loadable::Loading;
        dispatch.error = None;
        if matches!(self.confirm, Some(Confirm::Dispatch { .. })) {
            self.confirm = None;
        }
        self.tokens.inputs = self.tokens.issue();
        Some(self.tokens.inputs)
    }

    /// Applies the inputs of the selected workflow.
    pub(crate) fn apply_inputs(
        &mut self,
        token: u64,
        result: Result<Option<Vec<WorkflowInput>>, String>,
    ) -> bool {
        if token != self.tokens.inputs {
            return false;
        }
        self.tokens.inputs = 0;
        let Some(dispatch) = &mut self.dispatch else {
            return false;
        };
        dispatch.inputs = match result {
            Ok(inputs) => Loadable::Ready(inputs.map(Arc::from)),
            Err(err) => Loadable::Failed(err),
        };
        true
    }

    /// Live refresh interval: short while a shown run is active.
    pub(crate) fn live_interval(&self) -> Duration {
        let list_active = self
            .runs
            .ready()
            .is_some_and(|list| list.runs.iter().any(WorkflowRun::is_active));
        let selected_active = self.selected_run().is_some_and(WorkflowRun::is_active);
        if list_active || selected_active {
            ACTIVE_INTERVAL
        } else {
            IDLE_INTERVAL
        }
    }
}

fn notice(result: Result<String, String>) -> Notice {
    match result {
        Ok(text) => Notice { ok: true, text },
        Err(text) => Notice { ok: false, text },
    }
}

/// What a live refresh tick does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LiveTick {
    /// The view is hidden: end the loop.
    Stop,
    /// A refresh is still running: wait for the next tick.
    Skip,
    /// Reload the runs (and the selected run).
    Refresh,
}

/// Time between two ticks of the live loop: the shortest refresh interval, so a list that
/// turns active (or finishes loading with active runs) is refreshed soon after.
pub(crate) const LIVE_STEP: Duration = ACTIVE_INTERVAL;

/// Live refresh while the view is visible: at most one loop, ended by the first hidden tick.
#[derive(Debug, Default)]
pub(crate) struct LiveRefresh {
    /// Id of the newest loop; older loops stop at their next tick.
    current: u64,
    running: bool,
    /// Time since the last refresh of the running loop, counted in [`LIVE_STEP`]s.
    waited: Duration,
}

impl LiveRefresh {
    /// Returns the id of a new loop to start, or `None` while one runs.
    pub(crate) const fn start(&mut self) -> Option<u64> {
        if self.running {
            return None;
        }
        self.running = true;
        self.waited = Duration::ZERO;
        self.current += 1;
        Some(self.current)
    }

    /// Decides one tick of loop `id`, one [`LIVE_STEP`] after the last; a hidden view ends
    /// the loop. `interval` is the current refresh interval, read at the tick, so it reflects
    /// a list that loaded after the loop started.
    pub(crate) fn tick(
        &mut self,
        id: u64,
        visible: bool,
        refreshing: bool,
        interval: Duration,
    ) -> LiveTick {
        if id != self.current {
            return LiveTick::Stop;
        }
        if !self.running || !visible {
            self.running = false;
            return LiveTick::Stop;
        }
        self.waited = self.waited.saturating_add(LIVE_STEP);
        if refreshing || self.waited < interval {
            LiveTick::Skip
        } else {
            self.waited = Duration::ZERO;
            LiveTick::Refresh
        }
    }

    /// The list was reloaded another way (refresh, first load, after an operation): the next
    /// live refresh waits a whole interval from now.
    pub(crate) const fn reloaded(&mut self) {
        self.waited = Duration::ZERO;
    }

    /// `true` while a loop runs.
    #[cfg(test)]
    pub(crate) const fn is_running(&self) -> bool {
        self.running
    }
}

/// Badge tone of a run or job state.
pub(crate) const fn state_tone(status: RunStatus, conclusion: RunConclusion) -> Tone {
    match status {
        RunStatus::Completed => match conclusion {
            RunConclusion::Success => Tone::Success,
            RunConclusion::Failure | RunConclusion::TimedOut | RunConclusion::StartupFailure => {
                Tone::Danger
            }
            RunConclusion::ActionRequired => Tone::Warning,
            _ => Tone::Neutral,
        },
        RunStatus::Unknown => Tone::Neutral,
        _ => Tone::Warning,
    }
}
