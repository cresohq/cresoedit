use std::sync::LazyLock;

use creso_agents::ProviderId;
use creso_github::{IssueState, IssueSummary};
use creso_pilot::{
    FleetMode, IssueResult, ManualTestList, Platform, QueueEntry, ResultKind, RunStep, StopWait,
};

use super::{
    HINT_ISSUE_DONE, HINT_NO_PROVIDER, PilotControl, PilotRunSource, PilotRunState, PilotSource,
    PilotStatusDto, QUEUE_STALE_SECS, pilot_hints, pilot_status_dto, queue_is_stale, step_key,
};

static EMPTY: LazyLock<ManualTestList> = LazyLock::new(ManualTestList::default);

/// A source with nothing but the mode and the runs.
fn bare<'a>(mode: FleetMode, runs: &'a [PilotRunSource<'a>]) -> PilotSource<'a> {
    PilotSource {
        mode,
        label: "label",
        runs,
        queue: &[],
        results: &[],
        manual_tests: &EMPTY,
        start_blocker: None,
        finished: 0,
        queue_loading: false,
        queue_loaded_at: None,
        error: None,
    }
}

fn run(issue: &IssueSummary, slot: u8, step: RunStep, retry_at: Option<u64>) -> PilotRunSource<'_> {
    PilotRunSource {
        issue,
        slot,
        step,
        retry_at,
        provider: None,
        started_at: 0,
        chat_id: None,
    }
}

fn issue(number: u64) -> IssueSummary {
    IssueSummary {
        number,
        title: format!("Issue {number}"),
        body: String::new(),
        labels: Vec::new(),
        created_at: String::new(),
        url: format!("https://github.com/o/r/issues/{number}"),
        state: IssueState::Open,
    }
}

fn result(number: u64, kind: ResultKind, at: u64) -> IssueResult {
    IssueResult {
        issue: number,
        title: format!("Issue {number}"),
        kind,
        url: None,
        detail: String::new(),
        provider: Some(ProviderId::Codex),
        finished_at: at,
        chat_id: None,
    }
}

#[test]
fn maps_running_state_with_current_issue_queue_and_results() {
    let current = issue(7);
    let queue = vec![
        QueueEntry {
            issue: issue(8),
            waiting_on: vec![7],
            needs: None,
        },
        QueueEntry {
            issue: issue(9),
            waiting_on: Vec::new(),
            needs: Some(Platform::Linux),
        },
    ];
    let results = vec![
        result(1, ResultKind::Merged, 10),
        result(2, ResultKind::Blocked, 20),
    ];
    let tests = ManualTestList::parse("## [ ] #1 Issue 1\n1. Try it\n");
    let runs = [PilotRunSource {
        issue: &current,
        slot: 2,
        step: RunStep::Working,
        retry_at: Some(999),
        provider: Some(ProviderId::Claude),
        started_at: 100,
        chat_id: Some("chat-1"),
    }];
    let dto = pilot_status_dto(&PilotSource {
        mode: FleetMode::Running,
        label: "Running",
        runs: &runs,
        queue: &queue,
        results: &results,
        manual_tests: &tests,
        start_blocker: None,
        finished: 2,
        queue_loading: false,
        queue_loaded_at: None,
        error: None,
    });
    assert_eq!(dto.state, PilotRunState::Running);
    let current = dto.current.as_ref();
    assert_eq!(current.map(|c| c.phase.as_str()), Some("Agent working"));
    assert_eq!(
        current.and_then(|c| c.provider.as_deref()),
        Some("Claude Code")
    );
    assert_eq!(current.and_then(|c| c.chat_id.as_deref()), Some("chat-1"));
    assert_eq!(
        current.map(|c| (c.slot, c.step.as_str())),
        Some((2, "working"))
    );
    assert_eq!(dto.runs.len(), 1);
    assert_eq!(dto.state_label, "Running");
    // Only shown while waiting.
    assert_eq!(dto.retry_at, None);
    assert_eq!(current.and_then(|c| c.retry_at), None);
    assert_eq!(
        dto.queue.first().map(|q| q.waiting_on.clone()),
        Some(vec![7])
    );
    let needs: Vec<Option<&str>> = dto.queue.iter().map(|q| q.needs.as_deref()).collect();
    assert_eq!(needs, [None, Some("Needs Linux")]);
    // Newest first.
    assert_eq!(dto.results.first().map(|r| r.number), Some(2));
    assert_eq!(
        dto.results.first().map(|r| r.label.as_str()),
        Some("Blocked")
    );
    assert_eq!(dto.manual_tests.first().map(|t| t.tested), Some(false));
    // Running: Start is not offered.
    assert!(!dto.can_start);
}

#[test]
fn pausing_and_waiting_map_to_their_states() {
    let one = issue(1);
    let two = issue(2);
    let blocked = |mode, runs| PilotSource {
        start_blocker: Some("Add a provider"),
        ..bare(mode, runs)
    };
    let finishing = [run(&one, 1, RunStep::Finishing, None)];
    assert_eq!(
        pilot_status_dto(&blocked(FleetMode::Paused, &finishing)).state,
        PilotRunState::Paused
    );
    let both_waiting = [
        run(&one, 1, RunStep::Waiting, Some(80)),
        run(&two, 2, RunStep::Waiting, Some(50)),
    ];
    let waiting = pilot_status_dto(&blocked(FleetMode::Running, &both_waiting));
    assert_eq!(waiting.state, PilotRunState::Waiting);
    // The earliest retry of all waiting runs.
    assert_eq!(waiting.retry_at, Some(50));
    // Not startable while running, so no blocker is shown either.
    assert_eq!(waiting.start_blocker, None);
    // One run still works: the Pilot runs.
    let mixed = [
        run(&one, 1, RunStep::Waiting, Some(80)),
        run(&two, 2, RunStep::Working, None),
    ];
    let running = pilot_status_dto(&blocked(FleetMode::Running, &mixed));
    assert_eq!(running.state, PilotRunState::Running);
    assert_eq!(running.retry_at, None);
    assert_eq!(
        running.runs.first().and_then(|r| r.retry_at),
        Some(80),
        "each waiting run keeps its own retry time"
    );
    let idle = pilot_status_dto(&blocked(FleetMode::Idle, &[]));
    assert_eq!(idle.state, PilotRunState::Idle);
    assert!(!idle.can_start);
    assert_eq!(idle.start_blocker.as_deref(), Some("Add a provider"));
    let stopping = [run(&one, 1, RunStep::Stopping(StopWait::Abort), None)];
    assert_eq!(
        pilot_status_dto(&bare(FleetMode::Stopping, &stopping)).state,
        PilotRunState::Running
    );
}

#[test]
fn every_run_is_listed_and_current_is_the_first() {
    let (seven, nine) = (issue(7), issue(9));
    let runs = [
        run(&seven, 1, RunStep::AwaitingFinish, None),
        run(&nine, 2, RunStep::ResolvingConflict, None),
    ];
    let dto = pilot_status_dto(&bare(FleetMode::Running, &runs));
    let listed: Vec<(u64, u8, &str)> = dto
        .runs
        .iter()
        .map(|r| (r.number, r.slot, r.step.as_str()))
        .collect();
    assert_eq!(
        listed,
        [(7, 1, "awaiting_finish"), (9, 2, "resolving_conflict")]
    );
    assert_eq!(dto.current.as_ref().map(|c| c.number), Some(7));
    assert_eq!(
        dto.runs.get(1).map(|r| r.phase.as_str()),
        Some("Resolving conflicts")
    );
    assert_eq!(step_key(RunStep::Stopping(StopWait::Prepare)), "stopping");
}

#[test]
fn hints_for_new_results_and_waiting() {
    let empty = ManualTestList::default();
    let old_results = vec![result(1, ResultKind::Merged, 10)];
    let new_results = vec![
        result(1, ResultKind::Merged, 10),
        result(2, ResultKind::PrOpen, 20),
        result(3, ResultKind::Failed, 30),
    ];
    let four = issue(4);
    let waiting = [run(&four, 1, RunStep::Waiting, None)];
    let dto = |mode, runs, results: &[IssueResult], finished| {
        pilot_status_dto(&PilotSource {
            results,
            manual_tests: &empty,
            finished,
            ..bare(mode, runs)
        })
    };
    let before = dto(FleetMode::Running, &[], &old_results, 1);
    let after = dto(FleetMode::Running, &waiting, &new_results, 3);
    let hints = pilot_hints(Some(&before), &after);
    let kinds: Vec<_> = hints.iter().map(|(kind, _)| *kind).collect();
    assert_eq!(kinds, [HINT_ISSUE_DONE, HINT_ISSUE_DONE, HINT_NO_PROVIDER]);
    assert!(
        hints
            .first()
            .is_some_and(|(_, m)| m.contains("#2 Issue 2 — PR open"))
    );
    // First snapshot after connecting: no backlog of hints.
    assert_eq!(pilot_hints(None, &after).len(), 0);
    // Unchanged snapshot: nothing.
    assert_eq!(pilot_hints(Some(&after), &after).len(), 0);
}

#[test]
fn archiving_and_restoring_results_send_no_hints() {
    let empty = ManualTestList::default();
    let dto = |results: &[IssueResult], finished| {
        pilot_status_dto(&PilotSource {
            results,
            manual_tests: &empty,
            finished,
            ..bare(FleetMode::Idle, &[])
        })
    };
    let all = vec![
        result(1, ResultKind::Merged, 10),
        result(2, ResultKind::PrOpen, 20),
        result(3, ResultKind::Failed, 30),
    ];
    let before = dto(&all, 3);
    let without_newest = dto(all.get(..2).unwrap_or_default(), 3);
    // The newest result archived, everything archived, and the newest restored again.
    assert_eq!(pilot_hints(Some(&before), &without_newest).len(), 0);
    assert_eq!(pilot_hints(Some(&before), &dto(&[], 3)).len(), 0);
    assert_eq!(pilot_hints(Some(&without_newest), &before).len(), 0);
    // An issue finishing after "Archive all" still sends its hint.
    let finished = dto(&[result(4, ResultKind::Merged, 40)], 4);
    let hints = pilot_hints(Some(&dto(&[], 3)), &finished);
    assert_eq!(hints.len(), 1);
    assert!(hints.first().is_some_and(|(_, m)| m.contains("#4 ")));
}

#[test]
fn refresh_actions_round_trip_and_unknown_actions_fail() -> Result<(), serde_json::Error> {
    for (action, raw) in [
        (PilotControl::Refresh, r#""refresh""#),
        (PilotControl::RefreshIfStale, r#""refresh_if_stale""#),
        (PilotControl::Play, r#""play""#),
        (
            PilotControl::StopIssue { issue: 12 },
            r#"{"stop_issue":{"issue":12}}"#,
        ),
    ] {
        assert_eq!(serde_json::to_string(&action)?, raw);
        assert_eq!(serde_json::from_str::<PilotControl>(raw)?, action);
    }
    assert!(serde_json::from_str::<PilotControl>(r#""reload""#).is_err());
    Ok(())
}

#[test]
fn queue_goes_stale_after_the_threshold() {
    assert!(queue_is_stale(None, 0));
    assert!(!queue_is_stale(Some(1_000), 1_000));
    assert!(!queue_is_stale(Some(1_000), 1_000 + QUEUE_STALE_SECS - 1));
    assert!(queue_is_stale(Some(1_000), 1_000 + QUEUE_STALE_SECS));
    // The desktop clock was set back: reload once instead of trusting a future load time.
    assert!(queue_is_stale(Some(1_000), 10));
}

#[test]
fn queue_state_and_error_reach_the_dto_and_old_payloads_still_parse()
-> Result<(), serde_json::Error> {
    let empty = ManualTestList::default();
    let dto = pilot_status_dto(&PilotSource {
        manual_tests: &empty,
        queue_loading: true,
        queue_loaded_at: Some(42),
        error: Some("gh is not signed in"),
        ..bare(FleetMode::Idle, &[])
    });
    assert!(dto.queue_loading);
    assert_eq!(dto.queue_loaded_at, Some(42));
    assert_eq!(dto.error.as_deref(), Some("gh is not signed in"));
    // A payload from a desktop without the queue fields.
    let old = r#"{"state":"idle","state_label":"Idle","current":null,"retry_at":null,
        "queue":[],"results":[],"manual_tests":[]}"#;
    let parsed: PilotStatusDto = serde_json::from_str(old)?;
    assert!(!parsed.queue_loading);
    assert_eq!(parsed.queue_loaded_at, None);
    assert_eq!(parsed.error, None);
    assert_eq!(parsed.runs, Vec::new());
    // A payload from a desktop that only sent `current` (before parallel runs).
    let single = r#"{"state":"running","state_label":"Running","current":{"number":3,
        "title":"T","url":"u","phase":"Agent working","provider":null,"started_at":1,
        "chat_id":null},"retry_at":null,"queue":[],"results":[],"manual_tests":[]}"#;
    let parsed: PilotStatusDto = serde_json::from_str(single)?;
    assert_eq!(
        parsed.current.map(|c| (c.slot, c.step)),
        Some((0, String::new()))
    );
    Ok(())
}
