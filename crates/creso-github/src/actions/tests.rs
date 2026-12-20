use std::error::Error;
use std::fs;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use super::commands::{
    describe_action_error, describe_log_error, dispatch_args, job_log_args, operation_args,
    run_list_args, run_view_args, workflow_yaml_args,
};
use super::{
    DispatchRequest, RunConclusion, RunOperation, RunStatus, parse_run_detail, parse_run_list,
    parse_workflow_list,
};
use crate::{CancelToken, GhCli, GhError};

const RUN_LIST: &str = r#"[
  {"databaseId": 101, "number": 42, "attempt": 1, "workflowName": "CI",
   "workflowDatabaseId": 7, "displayTitle": "Fix the build", "headBranch": "main",
   "headSha": "0123456789abcdef", "event": "push", "status": "completed",
   "conclusion": "failure", "createdAt": "2026-12-13T10:00:00Z",
   "updatedAt": "2026-12-13T10:05:00Z", "url": "https://github.com/o/r/actions/runs/101"},
  {"databaseId": 102, "number": 43, "attempt": 2, "workflowName": "CI",
   "workflowDatabaseId": 7, "displayTitle": "Next", "headBranch": "feature",
   "headSha": "fedcba", "event": "pull_request", "status": "in_progress",
   "conclusion": "", "createdAt": "", "updatedAt": "", "url": ""}
]"#;

const RUN_VIEW: &str = r#"{"databaseId": 101, "number": 42, "attempt": 1, "workflowName": "CI",
  "status": "completed", "conclusion": "failure", "headSha": "0123456789",
  "jobs": [
    {"databaseId": 9001, "name": "test", "status": "completed", "conclusion": "failure",
     "url": "https://github.com/o/r/actions/runs/101/job/9001",
     "steps": [
       {"number": 1, "name": "Set up job", "status": "completed", "conclusion": "success"},
       {"number": 2, "name": "cargo test", "status": "completed", "conclusion": "failure"}
     ]},
    {"databaseId": 9002, "name": "lint", "status": "completed", "conclusion": "success",
     "url": "", "steps": []}
  ]}"#;

#[test]
fn parses_run_list_fixture() -> Result<(), Box<dyn Error>> {
    let runs = parse_run_list(RUN_LIST)?;
    assert_eq!(runs.len(), 2);
    let failed = runs.first().ok_or("missing run")?;
    assert_eq!(failed.id, 101);
    assert_eq!(failed.number, 42);
    assert_eq!(failed.workflow_name, "CI");
    assert_eq!(failed.workflow_id, 7);
    assert_eq!(failed.branch, "main");
    assert_eq!(failed.short_sha(), "0123456");
    assert_eq!(failed.status, RunStatus::Completed);
    assert_eq!(failed.conclusion, RunConclusion::Failure);
    assert_eq!(failed.state_label(), "Failed");
    let active = runs.get(1).ok_or("missing run")?;
    assert!(active.is_active());
    assert_eq!(active.conclusion, RunConclusion::None);
    assert_eq!(active.state_label(), "In progress");
    assert_eq!(active.short_sha(), "fedcba");
    assert_eq!(parse_run_list("[]")?.len(), 0);
    assert!(parse_run_list("not json").is_err());
    Ok(())
}

#[test]
fn parses_run_detail_with_jobs_and_failed_steps() -> Result<(), Box<dyn Error>> {
    let detail = parse_run_detail(RUN_VIEW)?;
    assert_eq!(detail.run.id, 101);
    assert_eq!(detail.jobs.len(), 2);
    let test = detail.jobs.first().ok_or("missing job")?;
    assert_eq!(test.id, 9001);
    assert!(test.is_failed());
    assert_eq!(test.failed_steps().collect::<Vec<_>>(), ["cargo test"]);
    let lint = detail.jobs.get(1).ok_or("missing job")?;
    assert!(!lint.is_failed());
    assert_eq!(lint.state_label(), "Success");
    Ok(())
}

#[test]
fn parses_workflow_list() -> Result<(), Box<dyn Error>> {
    let workflows = parse_workflow_list(
        r#"[{"id":7,"name":"CI","path":".github/workflows/ci.yml","state":"active"},
            {"id":8,"name":"Old","path":"old.yml","state":"disabled_manually"},
            {"id":9,"name":"Dependabot Updates","path":"dynamic/dependabot/dependabot-updates","state":"active"}]"#,
    )?;
    assert_eq!(workflows.len(), 3);
    assert!(workflows.first().is_some_and(super::Workflow::is_active));
    assert!(
        workflows
            .first()
            .is_some_and(super::Workflow::is_dispatchable)
    );
    assert!(!workflows.get(1).is_some_and(super::Workflow::is_active));
    assert!(
        !workflows
            .get(1)
            .is_some_and(super::Workflow::is_dispatchable)
    );
    let dynamic = workflows.get(2).ok_or("missing workflow")?;
    assert!(dynamic.is_active() && dynamic.is_dynamic());
    assert!(!dynamic.is_dispatchable());
    Ok(())
}

#[test]
fn operations_are_offered_only_for_eligible_runs() -> Result<(), Box<dyn Error>> {
    let runs = parse_run_list(RUN_LIST)?;
    let failed = runs.first().ok_or("missing run")?;
    let active = runs.get(1).ok_or("missing run")?;
    assert!(RunOperation::RerunFailed.is_eligible(failed));
    assert!(RunOperation::RerunAll.is_eligible(failed));
    assert!(!RunOperation::Cancel.is_eligible(failed));
    assert!(!RunOperation::RerunFailed.is_eligible(active));
    assert!(!RunOperation::RerunAll.is_eligible(active));
    assert!(RunOperation::Cancel.is_eligible(active));
    let mut success = failed.clone();
    success.conclusion = RunConclusion::Success;
    assert!(!RunOperation::RerunFailed.is_eligible(&success));
    assert!(RunOperation::RerunAll.is_eligible(&success));
    for conclusion in [RunConclusion::Cancelled, RunConclusion::TimedOut] {
        success.conclusion = conclusion;
        assert!(RunOperation::RerunFailed.is_eligible(&success));
    }
    Ok(())
}

#[test]
fn confirmation_names_repository_and_run() -> Result<(), Box<dyn Error>> {
    let runs = parse_run_list(RUN_LIST)?;
    let run = runs.first().ok_or("missing run")?;
    assert_eq!(
        RunOperation::RerunFailed.confirmation("o/r", run),
        "Rerun the failed jobs of CI run #42 (attempt 1, push on main @ 0123456) in o/r?"
    );
    assert!(
        RunOperation::Cancel
            .confirmation("o/r", run)
            .starts_with("Cancel CI run #42")
    );
    Ok(())
}

#[test]
fn builds_cli_arguments_with_explicit_repository() {
    assert_eq!(
        run_list_args("o/r").get(..6),
        Some(
            ["run", "list", "--repo", "o/r", "--limit", "30"]
                .map(String::from)
                .as_slice()
        )
    );
    let view = run_view_args("o/r", 101);
    assert_eq!(
        view.get(..5),
        Some(
            ["run", "view", "101", "--repo", "o/r"]
                .map(String::from)
                .as_slice()
        )
    );
    assert!(view.last().is_some_and(|fields| fields.ends_with(",jobs")));
    assert_eq!(
        job_log_args("o/r", 9001, true),
        [
            "run",
            "view",
            "--repo",
            "o/r",
            "--job",
            "9001",
            "--log-failed"
        ]
    );
    assert_eq!(
        job_log_args("o/r", 9001, false).last().map(String::as_str),
        Some("--log")
    );
    assert_eq!(
        operation_args("o/r", RunOperation::RerunFailed, 101),
        ["run", "rerun", "101", "--repo", "o/r", "--failed"]
    );
    assert_eq!(
        operation_args("o/r", RunOperation::RerunAll, 101),
        ["run", "rerun", "101", "--repo", "o/r"]
    );
    assert_eq!(
        operation_args("o/r", RunOperation::Cancel, 101),
        ["run", "cancel", "101", "--repo", "o/r"]
    );
    assert_eq!(
        workflow_yaml_args("o/r", 7, "main"),
        [
            "workflow", "view", "7", "--repo", "o/r", "--ref", "main", "--yaml"
        ]
    );
    assert_eq!(
        workflow_yaml_args("o/r", 7, ""),
        ["workflow", "view", "7", "--repo", "o/r", "--yaml"]
    );
    let request = DispatchRequest {
        workflow_id: 7,
        git_ref: String::from("release/1.0"),
        inputs: vec![
            (String::from("channel"), String::from("beta")),
            (String::from("note"), String::from("a = b; $(rm)")),
        ],
    };
    assert_eq!(
        dispatch_args("o/r", &request),
        [
            "workflow",
            "run",
            "7",
            "--repo",
            "o/r",
            "--ref",
            "release/1.0",
            "-f",
            "channel=beta",
            "-f",
            "note=a = b; $(rm)",
        ]
    );
}

#[test]
fn describes_permission_and_log_errors() {
    let denied = GhError::Command {
        command: String::from("run rerun"),
        message: String::from("HTTP 403: Resource not accessible by integration"),
    };
    assert_eq!(
        describe_action_error("rerun the failed jobs", "o/r", &denied),
        "You do not have permission to rerun the failed jobs in o/r. GitHub said: HTTP 403: Resource not accessible by integration"
    );
    let other = GhError::Timeout(String::from("run rerun"));
    assert_eq!(
        describe_action_error("cancel the run", "o/r", &other),
        "Could not cancel the run: gh run rerun timed out"
    );
    let running = GhError::Command {
        command: String::from("run view"),
        message: String::from(
            "run 101 is still in progress; logs will be available when it is complete",
        ),
    };
    assert_eq!(
        describe_log_error(&running),
        "The log is available once the job has finished."
    );
    let gone = GhError::Command {
        command: String::from("run view"),
        message: String::from("failed to get run log: log not found"),
    };
    assert!(describe_log_error(&gone).contains("retention"));
}

#[test]
fn cleans_a_real_failed_step_log() {
    let raw = "linux\tRun workspace tests\t2026-12-13T06:29:35.9709025Z \n\
linux\tRun workspace tests\t2026-12-13T06:29:35.9710384Z \u{1b}[1m\u{1b}[91merror\u{1b}[0m: test failed, to rerun pass `-p creso-ssh --lib`\n\
linux\tRun workspace tests\t2026-12-13T06:29:36.0128052Z ##[error]Process completed with exit code 101.\n";
    let log = super::RunLog::from_gh(raw, false);
    assert_eq!(
        log.text,
        "── Run workspace tests\n\nerror: test failed, to rerun pass `-p creso-ssh --lib`\nError: Process completed with exit code 101."
    );
}

/// Writes an executable fake `gh` that records its arguments in `args.txt`.
#[cfg(unix)]
fn fake_gh(dir: &Path, body: &str) -> Result<PathBuf, Box<dyn Error>> {
    let binary = dir.join("gh");
    let log = dir.join("args.txt");
    fs::write(
        &binary,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\n{body}\n",
            log.display()
        ),
    )?;
    fs::set_permissions(&binary, fs::Permissions::from_mode(0o700))?;
    Ok(binary)
}

#[cfg(windows)]
fn fake_gh(dir: &Path, body: &str) -> Result<PathBuf, Box<dyn Error>> {
    let binary = dir.join("gh.cmd");
    fs::write(
        &binary,
        format!("@echo off\r\n>>\"%~dp0args.txt\" echo %*\r\n{body}\r\n"),
    )?;
    Ok(binary)
}

#[test]
fn failed_rerun_reports_the_permission_error() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let binary = fake_gh(
        dir.path(),
        #[cfg(windows)]
        "echo HTTP 403: Must have admin rights to Repository. >&2\r\nexit /b 1",
        #[cfg(unix)]
        "echo 'HTTP 403: Must have admin rights to Repository.' >&2\nexit 1",
    )?;
    let gh = GhCli::new(binary, Some(dir.path().to_path_buf()));
    let err = gh
        .run_operation("o/r", RunOperation::RerunFailed, 101)
        .err()
        .ok_or("rerun should fail")?;
    assert!(describe_action_error("rerun", "o/r", &err).starts_with("You do not have permission"));
    let recorded = fs::read_to_string(dir.path().join("args.txt"))?;
    assert_eq!(recorded.trim(), "run rerun 101 --repo o/r --failed");
    Ok(())
}

#[test]
fn reads_capped_job_logs() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let binary = fake_gh(
        dir.path(),
        #[cfg(windows)]
        "for /l %%i in (0,1,29999) do echo job\tstep\t2026-12-13T10:00:00.0000000Z line %%i padding padding",
        #[cfg(unix)]
        "i=0; while [ $i -lt 30000 ]; do printf 'job\\tstep\\t2026-12-13T10:00:00.0000000Z line %s padding padding\\n' $i; i=$((i+1)); done",
    )?;
    let gh = GhCli::new(binary, None);
    let log = gh.job_log("o/r", 9001, false)?;
    assert!(log.truncated);
    assert!(log.lines <= super::log::LOG_LINE_LIMIT);
    assert!(log.text.ends_with("line 29999 padding padding"));
    Ok(())
}

#[test]
fn cancel_token_stops_a_running_command() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    #[cfg(unix)]
    let binary = fake_gh(dir.path(), "exec sleep 30")?;
    #[cfg(windows)]
    let binary = fake_gh(dir.path(), ":wait\r\ngoto wait")?;
    let token = CancelToken::new();
    let gh = GhCli::new(binary, None).with_cancel(token.clone());
    let started = Instant::now();
    let canceller = thread::spawn(move || {
        thread::sleep(Duration::from_millis(200));
        token.cancel();
    });
    let result = gh.list_runs("o/r");
    let _ = canceller.join();
    assert!(matches!(result, Err(GhError::Cancelled(_))));
    assert!(started.elapsed() < Duration::from_secs(10));
    // A cancelled token refuses new commands without starting `gh`.
    assert!(matches!(gh.list_runs("o/r"), Err(GhError::Cancelled(_))));
    Ok(())
}
