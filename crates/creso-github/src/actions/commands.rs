//! `gh run` / `gh workflow` commands. All of them block: call them on a background thread.
//!
//! Every command names the repository with `--repo`, so a request goes to the repository the
//! user saw, never to whatever the working directory resolves to later. The argument lists are
//! built by pure functions so they can be tested without running `gh`.

use super::{
    DispatchRequest, RUN_FIELDS, RunDetail, RunLog, RunOperation, Workflow, WorkflowRun,
    parse_run_detail, parse_run_list, parse_workflow_list,
};
use crate::{GhCli, GhError};

/// Number of runs the list shows.
pub const RUN_LIST_LIMIT: usize = 30;
/// Bytes of log output read from `gh`; older output is dropped.
pub const LOG_BYTE_LIMIT: usize = 512 * 1024;

/// `gh run list` for `repo`.
pub fn run_list_args(repo: &str) -> Vec<String> {
    to_owned(&[
        "run",
        "list",
        "--repo",
        repo,
        "--limit",
        &RUN_LIST_LIMIT.to_string(),
        "--json",
        RUN_FIELDS,
    ])
}

/// `gh run view` with jobs for run `id` of `repo`.
pub fn run_view_args(repo: &str, id: u64) -> Vec<String> {
    let fields = format!("{RUN_FIELDS},jobs");
    to_owned(&[
        "run",
        "view",
        &id.to_string(),
        "--repo",
        repo,
        "--json",
        &fields,
    ])
}

/// `gh run view --job … --log` (or `--log-failed` for the failed steps only).
pub fn job_log_args(repo: &str, job_id: u64, failed_only: bool) -> Vec<String> {
    let flag = if failed_only { "--log-failed" } else { "--log" };
    to_owned(&[
        "run",
        "view",
        "--repo",
        repo,
        "--job",
        &job_id.to_string(),
        flag,
    ])
}

/// `gh run rerun [--failed]` or `gh run cancel` for run `id` of `repo`.
pub fn operation_args(repo: &str, operation: RunOperation, id: u64) -> Vec<String> {
    let id = id.to_string();
    match operation {
        RunOperation::RerunFailed => to_owned(&["run", "rerun", &id, "--repo", repo, "--failed"]),
        RunOperation::RerunAll => to_owned(&["run", "rerun", &id, "--repo", repo]),
        RunOperation::Cancel => to_owned(&["run", "cancel", &id, "--repo", repo]),
    }
}

/// `gh workflow list` for `repo`.
pub fn workflow_list_args(repo: &str) -> Vec<String> {
    to_owned(&[
        "workflow",
        "list",
        "--repo",
        repo,
        "--limit",
        "100",
        "--json",
        "id,name,path,state",
    ])
}

/// `gh workflow view --yaml` of workflow `id` at `git_ref` (the default branch when empty).
pub fn workflow_yaml_args(repo: &str, id: u64, git_ref: &str) -> Vec<String> {
    let id = id.to_string();
    if git_ref.is_empty() {
        return to_owned(&["workflow", "view", &id, "--repo", repo, "--yaml"]);
    }
    to_owned(&[
        "workflow", "view", &id, "--repo", repo, "--ref", git_ref, "--yaml",
    ])
}

/// `gh workflow run` with the ref and one `-f name=value` per input.
pub fn dispatch_args(repo: &str, request: &DispatchRequest) -> Vec<String> {
    let mut args = to_owned(&[
        "workflow",
        "run",
        &request.workflow_id.to_string(),
        "--repo",
        repo,
        "--ref",
        &request.git_ref,
    ]);
    for (name, value) in &request.inputs {
        args.push(String::from("-f"));
        args.push(format!("{name}={value}"));
    }
    args
}

fn to_owned(args: &[&str]) -> Vec<String> {
    args.iter().map(|arg| (*arg).to_owned()).collect()
}

fn as_refs(args: &[String]) -> Vec<&str> {
    args.iter().map(String::as_str).collect()
}

impl GhCli {
    /// The newest runs of `repo` (any workflow, branch, and state).
    ///
    /// # Errors
    ///
    /// Returns [`GhError`] when `gh` fails or prints unexpected JSON.
    pub fn list_runs(&self, repo: &str) -> Result<Vec<WorkflowRun>, GhError> {
        let out = self.run(&as_refs(&run_list_args(repo)))?;
        Ok(parse_run_list(&out)?)
    }

    /// One run with its jobs and steps.
    ///
    /// # Errors
    ///
    /// Returns [`GhError`] when `gh` fails or prints unexpected JSON.
    pub fn run_detail(&self, repo: &str, id: u64) -> Result<RunDetail, GhError> {
        let out = self.run(&as_refs(&run_view_args(repo, id)))?;
        Ok(parse_run_detail(&out)?)
    }

    /// The log of one job, capped to its last [`LOG_BYTE_LIMIT`] bytes.
    ///
    /// # Errors
    ///
    /// Returns [`GhError`] when `gh` fails (e.g. the log is not available yet or anymore).
    pub fn job_log(&self, repo: &str, job_id: u64, failed_only: bool) -> Result<RunLog, GhError> {
        let out = self.run_tail(
            &as_refs(&job_log_args(repo, job_id, failed_only)),
            LOG_BYTE_LIMIT,
        )?;
        Ok(RunLog::from_gh(&out.text, out.truncated))
    }

    /// Reruns or cancels run `id` of `repo`.
    ///
    /// # Errors
    ///
    /// Returns [`GhError`] when GitHub rejects the request (state, permissions, age).
    pub fn run_operation(
        &self,
        repo: &str,
        operation: RunOperation,
        id: u64,
    ) -> Result<(), GhError> {
        self.run(&as_refs(&operation_args(repo, operation, id)))?;
        Ok(())
    }

    /// The workflows of `repo`.
    ///
    /// # Errors
    ///
    /// Returns [`GhError`] when `gh` fails or prints unexpected JSON.
    pub fn list_workflows(&self, repo: &str) -> Result<Vec<Workflow>, GhError> {
        let out = self.run(&as_refs(&workflow_list_args(repo)))?;
        Ok(parse_workflow_list(&out)?)
    }

    /// The YAML of workflow `id` at `git_ref`.
    ///
    /// # Errors
    ///
    /// Returns [`GhError`] when `gh` fails (e.g. the ref does not exist).
    pub fn workflow_yaml(&self, repo: &str, id: u64, git_ref: &str) -> Result<String, GhError> {
        self.run(&as_refs(&workflow_yaml_args(repo, id, git_ref)))
    }

    /// Starts a `workflow_dispatch` run.
    ///
    /// # Errors
    ///
    /// Returns [`GhError`] when GitHub rejects the request.
    pub fn dispatch_workflow(&self, repo: &str, request: &DispatchRequest) -> Result<(), GhError> {
        self.run(&as_refs(&dispatch_args(repo, request)))?;
        Ok(())
    }
}

/// Explains a failed run operation or dispatch, calling out missing permissions.
pub fn describe_action_error(what: &str, repo: &str, err: &GhError) -> String {
    match err {
        GhError::Command { message, .. } if looks_like_permission_error(message) => format!(
            "You do not have permission to {what} in {repo}. GitHub said: {}",
            first_line(message)
        ),
        other => format!("Could not {what}: {other}"),
    }
}

/// Explains why a job log could not be loaded.
pub fn describe_log_error(err: &GhError) -> String {
    let GhError::Command { message, .. } = err else {
        return format!("Could not load the log: {err}");
    };
    let lower = message.to_ascii_lowercase();
    if lower.contains("still in progress") {
        String::from("The log is available once the job has finished.")
    } else if lower.contains("not found") || lower.contains("http 410") || lower.contains("expired")
    {
        String::from("The log is not available. GitHub deletes logs after the retention period.")
    } else {
        format!("Could not load the log: {}", first_line(message))
    }
}

fn looks_like_permission_error(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    [
        "http 403",
        "resource not accessible",
        "must have admin rights",
        "permission",
        "forbidden",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

fn first_line(message: &str) -> &str {
    message.lines().next().unwrap_or(message).trim()
}
