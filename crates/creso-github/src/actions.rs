//! GitHub Actions through `gh run` and `gh workflow`: workflow runs, their jobs and logs,
//! reruns, cancellation, and manual dispatch.
//!
//! Types and parsing are pure; the blocking `gh` calls live in [`commands`].

pub mod commands;
pub mod dispatch;
pub mod log;
#[cfg(test)]
mod tests;

use serde::Deserialize;

pub use dispatch::{DispatchRequest, InputKind, WorkflowInput, parse_dispatch_inputs};
pub use log::RunLog;

/// Fields `gh run list` / `gh run view` return for a run.
pub(crate) const RUN_FIELDS: &str = "databaseId,number,attempt,workflowName,workflowDatabaseId,\
displayTitle,headBranch,headSha,event,status,conclusion,createdAt,updatedAt,url";

/// Where a run or job is in its lifecycle (`status`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunStatus {
    Queued,
    InProgress,
    Waiting,
    Requested,
    Pending,
    Completed,
    /// A value this version does not know.
    Unknown,
}

impl RunStatus {
    /// Maps the `status` string of `gh`.
    pub fn parse(raw: &str) -> Self {
        match raw.to_ascii_lowercase().as_str() {
            "queued" => Self::Queued,
            "in_progress" => Self::InProgress,
            "waiting" => Self::Waiting,
            "requested" => Self::Requested,
            "pending" => Self::Pending,
            "completed" => Self::Completed,
            _ => Self::Unknown,
        }
    }

    /// `true` while the run has not finished (it can be cancelled).
    pub const fn is_active(self) -> bool {
        matches!(
            self,
            Self::Queued | Self::InProgress | Self::Waiting | Self::Requested | Self::Pending
        )
    }
}

/// How a finished run or job ended (`conclusion`; [`RunConclusion::None`] while running).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunConclusion {
    None,
    Success,
    Failure,
    Cancelled,
    Skipped,
    TimedOut,
    ActionRequired,
    Neutral,
    Stale,
    StartupFailure,
    /// A value this version does not know.
    Unknown,
}

impl RunConclusion {
    /// Maps the `conclusion` string of `gh`.
    pub fn parse(raw: &str) -> Self {
        match raw.to_ascii_lowercase().as_str() {
            "" => Self::None,
            "success" => Self::Success,
            "failure" => Self::Failure,
            "cancelled" => Self::Cancelled,
            "skipped" => Self::Skipped,
            "timed_out" => Self::TimedOut,
            "action_required" => Self::ActionRequired,
            "neutral" => Self::Neutral,
            "stale" => Self::Stale,
            "startup_failure" => Self::StartupFailure,
            _ => Self::Unknown,
        }
    }

    /// `true` for the endings "Re-run failed jobs" picks up.
    pub const fn is_failed(self) -> bool {
        matches!(self, Self::Failure | Self::Cancelled | Self::TimedOut)
    }
}

/// Short state label for a status and conclusion pair.
pub const fn state_label(status: RunStatus, conclusion: RunConclusion) -> &'static str {
    match status {
        RunStatus::Queued | RunStatus::Requested | RunStatus::Pending => "Queued",
        RunStatus::InProgress => "In progress",
        RunStatus::Waiting => "Waiting",
        RunStatus::Unknown => "Unknown",
        RunStatus::Completed => match conclusion {
            RunConclusion::Success => "Success",
            RunConclusion::Failure => "Failed",
            RunConclusion::Cancelled => "Cancelled",
            RunConclusion::Skipped => "Skipped",
            RunConclusion::TimedOut => "Timed out",
            RunConclusion::ActionRequired => "Action required",
            RunConclusion::Neutral => "Neutral",
            RunConclusion::Stale => "Stale",
            RunConclusion::StartupFailure => "Startup failure",
            RunConclusion::None | RunConclusion::Unknown => "Completed",
        },
    }
}

/// One workflow run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkflowRun {
    /// Run id (`databaseId`), used by `gh run view/rerun/cancel`.
    pub id: u64,
    /// Run number within its workflow (`#42`).
    pub number: u64,
    /// Attempt, raised by every rerun.
    pub attempt: u64,
    pub workflow_name: String,
    pub workflow_id: u64,
    /// Commit message or PR title the run shows.
    pub title: String,
    pub branch: String,
    pub sha: String,
    /// Trigger (`push`, `pull_request`, `workflow_dispatch`, …).
    pub event: String,
    pub status: RunStatus,
    pub conclusion: RunConclusion,
    pub created_at: String,
    pub updated_at: String,
    pub url: String,
}

impl WorkflowRun {
    /// First seven characters of the commit.
    pub fn short_sha(&self) -> &str {
        self.sha.get(..7).unwrap_or(&self.sha)
    }

    /// `true` while the run has not finished.
    pub const fn is_active(&self) -> bool {
        self.status.is_active()
    }

    /// Short state label (`Success`, `In progress`, …).
    pub const fn state_label(&self) -> &'static str {
        state_label(self.status, self.conclusion)
    }
}

/// One step of a job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobStep {
    pub number: u64,
    pub name: String,
    pub status: RunStatus,
    pub conclusion: RunConclusion,
}

/// One job of a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunJob {
    /// Job id, used by `gh run view --job`.
    pub id: u64,
    pub name: String,
    pub status: RunStatus,
    pub conclusion: RunConclusion,
    pub url: String,
    pub steps: Vec<JobStep>,
}

impl RunJob {
    /// Short state label (`Success`, `In progress`, …).
    pub const fn state_label(&self) -> &'static str {
        state_label(self.status, self.conclusion)
    }

    /// `true` when the job finished with a failure, cancellation, or timeout.
    pub fn is_failed(&self) -> bool {
        self.status == RunStatus::Completed && self.conclusion.is_failed()
    }

    /// Names of the steps that failed.
    pub fn failed_steps(&self) -> impl Iterator<Item = &str> {
        self.steps
            .iter()
            .filter(|step| step.conclusion.is_failed())
            .map(|step| step.name.as_str())
    }
}

/// A run with its jobs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunDetail {
    pub run: WorkflowRun,
    pub jobs: Vec<RunJob>,
}

/// A workflow of the repository (`gh workflow list`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Workflow {
    pub id: u64,
    pub name: String,
    /// File in the repository, e.g. `.github/workflows/ci.yml`.
    pub path: String,
    /// `active`, `disabled_manually`, …
    pub state: String,
}

impl Workflow {
    /// `true` when GitHub runs the workflow (disabled ones cannot be dispatched).
    pub fn is_active(&self) -> bool {
        self.state.eq_ignore_ascii_case("active")
    }

    /// `true` for a workflow GitHub manages itself (Copilot, Dependabot, …): its path is
    /// `dynamic/…`, not a file in the repository, so it cannot be started by hand.
    pub fn is_dynamic(&self) -> bool {
        self.path.starts_with("dynamic/")
    }

    /// `true` when the workflow can be offered in Run workflow: active and a file in the
    /// repository.
    pub fn is_dispatchable(&self) -> bool {
        self.is_active() && !self.is_dynamic()
    }
}

/// A change to a run the user starts explicitly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RunOperation {
    /// `gh run rerun --failed`.
    RerunFailed,
    /// `gh run rerun` (all jobs).
    RerunAll,
    /// `gh run cancel`.
    Cancel,
}

impl RunOperation {
    /// `true` when GitHub accepts this operation for `run` in its current state.
    pub fn is_eligible(self, run: &WorkflowRun) -> bool {
        match self {
            Self::RerunFailed => run.status == RunStatus::Completed && run.conclusion.is_failed(),
            Self::RerunAll => run.status == RunStatus::Completed,
            Self::Cancel => run.is_active(),
        }
    }

    /// Button label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::RerunFailed => "Rerun failed jobs",
            Self::RerunAll => "Rerun all jobs",
            Self::Cancel => "Cancel run",
        }
    }

    /// What the operation does, for error messages ("Could not …").
    pub const fn verb(self) -> &'static str {
        match self {
            Self::RerunFailed => "rerun the failed jobs",
            Self::RerunAll => "rerun all jobs",
            Self::Cancel => "cancel the run",
        }
    }

    /// Progress label while the request runs.
    pub const fn progress(self) -> &'static str {
        match self {
            Self::RerunFailed => "Requesting a rerun of the failed jobs…",
            Self::RerunAll => "Requesting a rerun of all jobs…",
            Self::Cancel => "Cancelling the run…",
        }
    }

    /// Question shown before the request, naming the repository and the run.
    pub fn confirmation(self, repo: &str, run: &WorkflowRun) -> String {
        let action = match self {
            Self::RerunFailed => "Rerun the failed jobs of",
            Self::RerunAll => "Rerun all jobs of",
            Self::Cancel => "Cancel",
        };
        format!(
            "{action} {} run #{} (attempt {}, {} on {} @ {}) in {repo}?",
            run.workflow_name,
            run.number,
            run.attempt,
            run.event,
            run.branch,
            run.short_sha()
        )
    }

    /// Result line after GitHub accepted the request.
    pub fn done(self, run: &WorkflowRun) -> String {
        match self {
            Self::RerunFailed => format!(
                "Requested a rerun of the failed jobs of run #{}.",
                run.number
            ),
            Self::RerunAll => format!("Requested a rerun of all jobs of run #{}.", run.number),
            Self::Cancel => format!("Requested cancellation of run #{}.", run.number),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawRun {
    #[serde(default)]
    database_id: u64,
    #[serde(default)]
    number: u64,
    #[serde(default)]
    attempt: u64,
    #[serde(default)]
    workflow_name: String,
    #[serde(default)]
    workflow_database_id: u64,
    #[serde(default)]
    display_title: String,
    #[serde(default)]
    head_branch: String,
    #[serde(default)]
    head_sha: String,
    #[serde(default)]
    event: String,
    #[serde(default)]
    status: String,
    #[serde(default)]
    conclusion: String,
    #[serde(default)]
    created_at: String,
    #[serde(default)]
    updated_at: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    jobs: Vec<RawJob>,
}

impl RawRun {
    fn into_run(self) -> (WorkflowRun, Vec<RawJob>) {
        let run = WorkflowRun {
            id: self.database_id,
            number: self.number,
            attempt: self.attempt.max(1),
            workflow_name: self.workflow_name,
            workflow_id: self.workflow_database_id,
            title: self.display_title,
            branch: self.head_branch,
            sha: self.head_sha,
            event: self.event,
            status: RunStatus::parse(&self.status),
            conclusion: RunConclusion::parse(&self.conclusion),
            created_at: self.created_at,
            updated_at: self.updated_at,
            url: self.url,
        };
        (run, self.jobs)
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawJob {
    #[serde(default)]
    database_id: u64,
    #[serde(default)]
    name: String,
    #[serde(default)]
    status: String,
    #[serde(default)]
    conclusion: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    steps: Vec<RawStep>,
}

#[derive(Debug, Deserialize)]
struct RawStep {
    #[serde(default)]
    number: u64,
    #[serde(default)]
    name: String,
    #[serde(default)]
    status: String,
    #[serde(default)]
    conclusion: String,
}

#[derive(Debug, Deserialize)]
struct RawWorkflow {
    #[serde(default)]
    id: u64,
    #[serde(default)]
    name: String,
    #[serde(default)]
    path: String,
    #[serde(default)]
    state: String,
}

/// Parses `gh run list --json …`.
///
/// # Errors
///
/// Returns the JSON error when the output does not match.
pub fn parse_run_list(json: &str) -> Result<Vec<WorkflowRun>, serde_json::Error> {
    let raw: Vec<RawRun> = serde_json::from_str(json)?;
    Ok(raw.into_iter().map(|run| run.into_run().0).collect())
}

/// Parses `gh run view --json …,jobs`.
///
/// # Errors
///
/// Returns the JSON error when the output does not match.
pub fn parse_run_detail(json: &str) -> Result<RunDetail, serde_json::Error> {
    let raw: RawRun = serde_json::from_str(json)?;
    let (run, jobs) = raw.into_run();
    let jobs = jobs
        .into_iter()
        .map(|job| RunJob {
            id: job.database_id,
            name: job.name,
            status: RunStatus::parse(&job.status),
            conclusion: RunConclusion::parse(&job.conclusion),
            url: job.url,
            steps: job
                .steps
                .into_iter()
                .map(|step| JobStep {
                    number: step.number,
                    name: step.name,
                    status: RunStatus::parse(&step.status),
                    conclusion: RunConclusion::parse(&step.conclusion),
                })
                .collect(),
        })
        .collect();
    Ok(RunDetail { run, jobs })
}

/// Parses `gh workflow list --json id,name,path,state`.
///
/// # Errors
///
/// Returns the JSON error when the output does not match.
pub fn parse_workflow_list(json: &str) -> Result<Vec<Workflow>, serde_json::Error> {
    let raw: Vec<RawWorkflow> = serde_json::from_str(json)?;
    Ok(raw
        .into_iter()
        .map(|workflow| Workflow {
            id: workflow.id,
            name: workflow.name,
            path: workflow.path,
            state: workflow.state,
        })
        .collect())
}
