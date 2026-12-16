use std::sync::Arc;

use creso_github::{
    DispatchRequest, RunConclusion, RunDetail, RunLog, RunOperation, RunStatus, Workflow,
    WorkflowInput, WorkflowRun,
};

use super::{
    ACTIVE_INTERVAL, ActionsModel, Confirm, IDLE_INTERVAL, LIVE_STEP, LiveRefresh, LiveTick,
    RunList, dispatch_question,
};
use crate::pull_requests::model::Loadable;

fn run(id: u64, status: RunStatus, conclusion: RunConclusion) -> WorkflowRun {
    WorkflowRun {
        id,
        number: id,
        attempt: 1,
        workflow_name: String::from("CI"),
        workflow_id: 7,
        title: String::from("Fix"),
        branch: String::from("main"),
        sha: String::from("0123456789"),
        event: String::from("push"),
        status,
        conclusion,
        created_at: String::new(),
        updated_at: String::new(),
        url: String::new(),
    }
}

fn list(repo: &str, runs: Vec<WorkflowRun>) -> RunList {
    RunList {
        repo: Arc::from(repo),
        runs: runs.into(),
    }
}

/// A model showing `runs` of `o/r` with run `selected` open.
fn loaded(runs: Vec<WorkflowRun>, selected: u64) -> ActionsModel {
    let mut model = ActionsModel::default();
    let (token, changed) = model.begin_list();
    assert!(changed);
    assert!(model.apply_list(token, Ok(list("o/r", runs.clone()))));
    let token = model.select(selected);
    let selected_run = runs.into_iter().find(|run| run.id == selected);
    if let Some(run) = selected_run {
        assert!(model.apply_detail(
            token,
            Ok(RunDetail {
                run,
                jobs: Vec::new()
            })
        ));
    }
    model
}

#[test]
fn stale_list_replies_are_dropped_after_switching_repositories() {
    let mut model = ActionsModel::default();
    let (old, _) = model.begin_list();
    model.reset();
    let (new, _) = model.begin_list();
    assert_ne!(old, new);
    assert!(!model.apply_list(old, Ok(list("old/repo", Vec::new()))));
    assert!(model.runs.is_loading());
    assert!(model.apply_list(new, Ok(list("new/repo", Vec::new()))));
    assert_eq!(model.repo().as_deref(), Some("new/repo"));
}

#[test]
fn unchanged_refreshes_do_not_report_a_change() {
    let runs = vec![run(1, RunStatus::Completed, RunConclusion::Success)];
    let mut model = loaded(runs.clone(), 1);
    let (token, changed) = model.begin_list();
    assert!(!changed, "a shown list does not flip to loading");
    assert!(model.list_in_flight());
    assert!(!model.apply_list(token, Ok(list("o/r", runs.clone()))));
    assert!(!model.list_in_flight());
    let token = model.select(1);
    let same = RunDetail {
        run: runs
            .first()
            .cloned()
            .unwrap_or_else(|| run(1, RunStatus::Unknown, RunConclusion::None)),
        jobs: Vec::new(),
    };
    assert!(!model.apply_detail(token, Ok(same)));
    assert!(model.detail.ready().is_some());
}

#[test]
fn rerun_needs_confirmation_and_is_not_submitted_twice() {
    let failed = run(1, RunStatus::Completed, RunConclusion::Failure);
    let mut model = loaded(vec![failed.clone()], 1);
    assert!(!model.can_request(RunOperation::Cancel));
    assert!(model.request(RunOperation::RerunFailed));
    assert_eq!(
        model.confirm.as_ref().map(Confirm::question).as_deref(),
        Some("Rerun the failed jobs of CI run #1 (attempt 1, push on main @ 0123456) in o/r?")
    );
    assert!(model.busy.is_none());
    let confirmed = model.confirm();
    assert!(matches!(
        confirmed,
        Some((
            Confirm::Operation {
                operation: RunOperation::RerunFailed,
                ..
            },
            _
        ))
    ));
    let token = confirmed.map_or(0, |(_, token)| token);
    assert!(model.busy.is_some());
    // A second click while it runs does nothing.
    assert!(!model.request(RunOperation::RerunAll));
    assert!(model.confirm().is_none());
    assert!(model.finish_operation(
        token,
        RunOperation::RerunFailed,
        &failed,
        Ok(String::from("ok"))
    ));
    assert!(model.busy.is_none());
    assert!(model.notice.as_ref().is_some_and(|notice| notice.ok));
    assert!(!model.can_request(RunOperation::RerunFailed));
    assert!(model.can_request(RunOperation::RerunAll));
}

#[test]
fn failed_rerun_shows_the_error_and_can_be_retried() {
    let failed = run(1, RunStatus::Completed, RunConclusion::Failure);
    let mut model = loaded(vec![failed.clone()], 1);
    assert!(model.request(RunOperation::RerunFailed));
    let token = model.confirm().map_or(0, |(_, token)| token);
    model.finish_operation(
        token,
        RunOperation::RerunFailed,
        &failed,
        Err(String::from(
            "You do not have permission to rerun the failed jobs in o/r.",
        )),
    );
    let notice = model.notice.clone();
    assert!(notice.is_some_and(|notice| !notice.ok && notice.text.contains("permission")));
    assert!(model.can_request(RunOperation::RerunFailed));
}

#[test]
fn a_new_attempt_can_be_rerun_again() {
    let failed = run(1, RunStatus::Completed, RunConclusion::Failure);
    let mut model = loaded(vec![failed.clone()], 1);
    assert!(model.request(RunOperation::RerunFailed));
    let token = model.confirm().map_or(0, |(_, token)| token);
    model.finish_operation(token, RunOperation::RerunFailed, &failed, Ok(String::new()));
    let mut second = failed;
    second.attempt = 2;
    let token = model.select(1);
    assert!(model.apply_detail(
        token,
        Ok(RunDetail {
            run: second,
            jobs: Vec::new()
        })
    ));
    assert!(model.can_request(RunOperation::RerunFailed));
}

#[test]
fn cancel_and_rerun_all_follow_eligibility() {
    let active = run(2, RunStatus::InProgress, RunConclusion::None);
    let mut model = loaded(vec![active.clone()], 2);
    assert!(model.can_request(RunOperation::Cancel));
    assert!(!model.can_request(RunOperation::RerunAll));
    assert!(!model.request(RunOperation::RerunFailed));
    assert!(model.request(RunOperation::Cancel));
    model.cancel_confirm();
    assert!(model.confirm.is_none());
    assert!(model.request(RunOperation::Cancel));
    let token = model.confirm().map_or(0, |(_, token)| token);
    model.finish_operation(token, RunOperation::Cancel, &active, Ok(String::new()));
    assert!(!model.can_request(RunOperation::Cancel));
    let success = run(3, RunStatus::Completed, RunConclusion::Success);
    let model = loaded(vec![success], 3);
    assert!(model.can_request(RunOperation::RerunAll));
    assert!(!model.can_request(RunOperation::RerunFailed));
}

#[test]
fn hidden_view_cancels_loads_back_to_idle() {
    let mut model = loaded(
        vec![run(1, RunStatus::Completed, RunConclusion::Failure)],
        1,
    );
    let log_token = model.open_log(9, String::from("test"), true);
    let (list_token, _) = model.begin_list();
    model.invalidate_loads();
    assert!(!model.list_in_flight());
    assert!(!model.apply_list(list_token, Ok(list("o/r", Vec::new()))));
    assert!(!model.apply_log(log_token, Ok(RunLog::default())));
    assert!(
        model
            .log
            .as_ref()
            .is_some_and(|log| log.content == Loadable::Idle)
    );
    // Loaded runs stay on screen.
    assert!(model.runs.ready().is_some());
}

#[test]
fn log_replies_apply_only_to_the_open_job() {
    let mut model = loaded(
        vec![run(1, RunStatus::Completed, RunConclusion::Failure)],
        1,
    );
    let first = model.open_log(9, String::from("test"), true);
    let second = model.open_log(10, String::from("lint"), false);
    assert!(!model.apply_log(first, Ok(RunLog::from_gh("a\tb\told", false))));
    assert!(model.apply_log(second, Ok(RunLog::from_gh("a\tb\tnew", false))));
    let shown = model
        .log
        .as_ref()
        .and_then(|log| log.content.ready().cloned());
    assert_eq!(
        shown.map(|log| log.text.to_string()).as_deref(),
        Some("── b\nnew")
    );
    model.deselect();
    assert!(model.log.is_none());
}

fn workflow() -> Workflow {
    Workflow {
        id: 7,
        name: String::from("Release"),
        path: String::from(".github/workflows/release.yml"),
        state: String::from("active"),
    }
}

#[test]
fn dispatch_flow_loads_inputs_and_confirms_the_target() -> Result<(), String> {
    let mut model = loaded(
        vec![run(1, RunStatus::Completed, RunConclusion::Success)],
        1,
    );
    let token = model.open_dispatch();
    assert!(model.apply_workflows(token, Ok(vec![workflow()])));
    let token = model.select_workflow(7, "main").ok_or("no form")?;
    let inputs = vec![WorkflowInput {
        name: String::from("channel"),
        description: String::new(),
        required: true,
        default: String::new(),
        kind: creso_github::InputKind::String,
    }];
    assert!(model.apply_inputs(token, Ok(Some(inputs))));
    let request = DispatchRequest {
        workflow_id: 7,
        git_ref: String::from("main"),
        inputs: vec![(String::from("channel"), String::from("beta"))],
    };
    assert!(model.request_dispatch(workflow(), request));
    assert_eq!(
        model.confirm.as_ref().map(Confirm::question).as_deref(),
        Some(
            "Run workflow Release (.github/workflows/release.yml) on main in o/r with channel=beta?"
        )
    );
    let confirmed = model.confirm();
    assert!(matches!(confirmed, Some((Confirm::Dispatch { .. }, _))));
    let token = confirmed.map_or(0, |(_, token)| token);
    assert!(model.finish_dispatch(token, Err(String::from("HTTP 422"))));
    assert_eq!(
        model
            .dispatch
            .as_ref()
            .and_then(|d| d.error.clone())
            .as_deref(),
        Some("HTTP 422")
    );
    assert!(!model.finish_dispatch(token, Ok(String::from("late"))));
    let retry = DispatchRequest {
        workflow_id: 7,
        git_ref: String::from("main"),
        inputs: Vec::new(),
    };
    assert!(model.request_dispatch(workflow(), retry));
    let token = model.confirm().map_or(0, |(_, token)| token);
    assert!(model.finish_dispatch(token, Ok(String::from("Started"))));
    assert!(model.dispatch.is_none());
    assert!(model.notice.as_ref().is_some_and(|notice| notice.ok));
    Ok(())
}

#[test]
fn non_dispatchable_workflows_and_stale_input_replies() -> Result<(), String> {
    let mut model = loaded(Vec::new(), 1);
    let token = model.open_dispatch();
    assert!(model.apply_workflows(token, Ok(vec![workflow()])));
    let first = model.select_workflow(7, "").ok_or("no form")?;
    let second = model.select_workflow(7, "v2").ok_or("no form")?;
    assert_eq!(
        model.dispatch.as_ref().map(|d| d.inputs_ref.as_str()),
        Some("v2")
    );
    assert!(!model.apply_inputs(first, Ok(Some(Vec::new()))));
    assert!(model.apply_inputs(second, Ok(None)));
    assert_eq!(
        model.dispatch.as_ref().map(|d| d.inputs.clone()),
        Some(Loadable::Ready(None))
    );
    model.close_dispatch();
    assert!(model.dispatch.is_none());
    Ok(())
}

#[test]
fn dispatch_question_without_inputs() {
    let request = DispatchRequest {
        workflow_id: 7,
        git_ref: String::from("v1.0"),
        inputs: Vec::new(),
    };
    assert_eq!(
        dispatch_question("o/r", &workflow(), &request),
        "Run workflow Release (.github/workflows/release.yml) on v1.0 in o/r?"
    );
}

#[test]
fn live_refresh_stops_when_hidden_and_never_runs_twice() {
    let mut live = LiveRefresh::default();
    let first = live.start();
    assert_eq!(first, Some(1));
    assert_eq!(live.start(), None);
    assert_eq!(
        live.tick(1, true, false, ACTIVE_INTERVAL),
        LiveTick::Refresh
    );
    assert_eq!(live.tick(1, true, true, ACTIVE_INTERVAL), LiveTick::Skip);
    assert_eq!(live.tick(1, false, false, ACTIVE_INTERVAL), LiveTick::Stop);
    assert!(!live.is_running());
    // Reopened: a new loop starts, and a late tick of the old loop stops it.
    assert_eq!(live.start(), Some(2));
    assert_eq!(live.tick(1, true, false, ACTIVE_INTERVAL), LiveTick::Stop);
    assert!(live.is_running());
    assert_eq!(
        live.tick(2, true, false, ACTIVE_INTERVAL),
        LiveTick::Refresh
    );
}

#[test]
fn live_refresh_reads_the_interval_at_every_tick() {
    let mut live = LiveRefresh::default();
    assert_eq!(live.start(), Some(1));
    // Idle list: refresh only once a whole idle interval has passed.
    let steps = IDLE_INTERVAL.as_secs() / LIVE_STEP.as_secs();
    for _ in 1..steps {
        assert_eq!(live.tick(1, true, false, IDLE_INTERVAL), LiveTick::Skip);
    }
    assert_eq!(live.tick(1, true, false, IDLE_INTERVAL), LiveTick::Refresh);
    // The list turned active (e.g. the first load finished with a running run): the next
    // step refreshes instead of waiting out the idle interval.
    assert_eq!(live.tick(1, true, false, IDLE_INTERVAL), LiveTick::Skip);
    assert_eq!(
        live.tick(1, true, false, ACTIVE_INTERVAL),
        LiveTick::Refresh
    );
    assert_eq!(
        live.tick(1, true, false, ACTIVE_INTERVAL),
        LiveTick::Refresh
    );
}

#[test]
fn live_interval_is_short_only_while_runs_are_active() {
    let model = loaded(
        vec![run(1, RunStatus::Completed, RunConclusion::Success)],
        1,
    );
    assert_eq!(model.live_interval(), IDLE_INTERVAL);
    let model = loaded(
        vec![
            run(1, RunStatus::Completed, RunConclusion::Success),
            run(2, RunStatus::Queued, RunConclusion::None),
        ],
        1,
    );
    assert_eq!(model.live_interval(), ACTIVE_INTERVAL);
}

#[test]
fn confirming_after_the_run_changed_sends_nothing() {
    let failed = run(1, RunStatus::Completed, RunConclusion::Failure);
    let mut model = loaded(vec![failed.clone()], 1);
    assert!(model.request(RunOperation::RerunAll));
    // Someone reran it on GitHub meanwhile: live refresh shows attempt 2 queued.
    let mut rerun = failed;
    rerun.attempt = 2;
    rerun.status = RunStatus::Queued;
    rerun.conclusion = RunConclusion::None;
    let token = model.select(1);
    assert!(model.apply_detail(
        token,
        Ok(RunDetail {
            run: rerun,
            jobs: Vec::new()
        })
    ));
    assert!(model.confirm().is_none());
    assert!(model.busy.is_none());
    assert!(model.notice.as_ref().is_some_and(|notice| !notice.ok));
}

#[test]
fn operation_results_survive_hiding_but_not_switching_repositories() {
    let active = run(2, RunStatus::InProgress, RunConclusion::None);
    let mut model = loaded(vec![active.clone()], 2);
    assert!(model.request(RunOperation::Cancel));
    let token = model.confirm().map_or(0, |(_, token)| token);
    model.invalidate_loads();
    assert!(model.finish_operation(token, RunOperation::Cancel, &active, Ok(String::new())));
    let mut model = loaded(vec![active.clone()], 2);
    assert!(model.request(RunOperation::Cancel));
    let token = model.confirm().map_or(0, |(_, token)| token);
    model.reset();
    assert!(!model.finish_operation(token, RunOperation::Cancel, &active, Ok(String::new())));
    assert!(model.notice.is_none());
}

#[test]
fn hiding_while_dispatch_loads_never_leaves_it_stuck() -> Result<(), String> {
    let mut model = loaded(Vec::new(), 1);
    let _ = model.open_dispatch();
    model.invalidate_loads();
    assert!(model.dispatch.is_none(), "a form without workflows closes");
    let token = model.open_dispatch();
    assert!(model.apply_workflows(token, Ok(vec![workflow()])));
    let _ = model.select_workflow(7, "main").ok_or("no form")?;
    model.invalidate_loads();
    let dispatch = model.dispatch.as_ref().ok_or("form closed")?;
    assert_eq!(dispatch.selected, None);
    assert_eq!(dispatch.inputs, Loadable::Idle);
    Ok(())
}
