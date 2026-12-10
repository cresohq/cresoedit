use creso_agents::ProviderId;
use creso_github::{IssueState, IssueSummary};
use creso_pilot::{
    IssueResult, ManualTestList, PilotState, Platform, QueueEntry, ResultKind, RunPhase,
};

use super::{
    HINT_ISSUE_DONE, HINT_NO_PROVIDER, PilotControl, PilotCurrentSource, PilotRunState,
    PilotSource, PilotStatusDto, QUEUE_STALE_SECS, pilot_hints, pilot_status_dto, queue_is_stale,
};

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
    let dto = pilot_status_dto(&PilotSource {
        state: PilotState::Working {
            issue: 7,
            phase: RunPhase::Working,
            provider: 0,
            pause_requested: false,
        },
        current: Some(PilotCurrentSource {
            issue: &current,
            provider: Some(ProviderId::Claude),
            started_at: 100,
            chat_id: Some("chat-1"),
        }),
        retry_at: Some(999),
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
    // Only shown while waiting.
    assert_eq!(dto.retry_at, None);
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
    let empty = ManualTestList::default();
    let source = |state| PilotSource {
        state,
        current: None,
        retry_at: Some(50),
        queue: &[],
        results: &[],
        manual_tests: &empty,
        start_blocker: Some("Add a provider"),
        finished: 0,
        queue_loading: false,
        queue_loaded_at: None,
        error: None,
    };
    let pausing = PilotState::Working {
        issue: 1,
        phase: RunPhase::Finishing,
        provider: 0,
        pause_requested: true,
    };
    assert_eq!(
        pilot_status_dto(&source(pausing)).state,
        PilotRunState::Paused
    );
    let waiting = pilot_status_dto(&source(PilotState::Waiting { issue: 1 }));
    assert_eq!(waiting.state, PilotRunState::Waiting);
    assert_eq!(waiting.retry_at, Some(50));
    let idle = pilot_status_dto(&source(PilotState::Idle));
    assert_eq!(idle.state, PilotRunState::Idle);
    assert!(!idle.can_start);
    assert_eq!(idle.start_blocker.as_deref(), Some("Add a provider"));
    // Not startable while waiting, so no blocker is shown either.
    assert_eq!(waiting.start_blocker, None);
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
    let dto = |state, results: &[IssueResult], finished| {
        pilot_status_dto(&PilotSource {
            state,
            current: None,
            retry_at: None,
            queue: &[],
            results,
            manual_tests: &empty,
            start_blocker: None,
            finished,
            queue_loading: false,
            queue_loaded_at: None,
            error: None,
        })
    };
    let before = dto(PilotState::Picking, &old_results, 1);
    let after = dto(PilotState::Waiting { issue: 4 }, &new_results, 3);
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
            state: PilotState::Idle,
            current: None,
            retry_at: None,
            queue: &[],
            results,
            manual_tests: &empty,
            start_blocker: None,
            finished,
            queue_loading: false,
            queue_loaded_at: None,
            error: None,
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
        state: PilotState::Idle,
        current: None,
        retry_at: None,
        queue: &[],
        results: &[],
        manual_tests: &empty,
        start_blocker: None,
        finished: 0,
        queue_loading: true,
        queue_loaded_at: Some(42),
        error: Some("gh is not signed in"),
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
    Ok(())
}
