use std::time::{Duration, SystemTime};

use serde_json::json;

use super::*;

fn epoch(secs: u64) -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(secs)
}

fn tool(call_id: &str, status: ToolCallStatus) -> ToolCallInfo {
    ToolCallInfo {
        call_id: call_id.to_owned(),
        name: String::new(),
        summary: String::from("ScheduleWakeup"),
        output: Some(String::from(
            "Next wakeup scheduled for 21:36:00 (in 1244s)",
        )),
        status,
        touched_files: Vec::new(),
    }
}

#[test]
fn declares_async_tasks_only_to_claude() {
    let claude = acp_client_capabilities(ProviderId::Claude);
    assert_eq!(
        claude.pointer("/_meta/jetbrains/air/capabilities"),
        Some(&json!(["asyncTasks"]))
    );
    assert_eq!(
        claude.pointer("/_meta/jetbrains/air/version"),
        Some(&json!(1))
    );
    assert_eq!(claude.pointer("/fs/readTextFile"), Some(&json!(false)));
    assert!(
        acp_client_capabilities(ProviderId::Cursor)
            .get("_meta")
            .is_none()
    );
}

#[test]
fn background_shell_task_lifecycle() -> Result<(), Box<dyn std::error::Error>> {
    let mut tracker = AsyncTaskTracker::default();
    let spawned = tracker.apply(&json!({
        "sessionUpdate": "async_task_spawned",
        "asyncTaskId": "b1",
        "name": "sleep 60",
        "taskType": "shell",
        "description": "sleep 60",
        "showInTranscript": true,
        "canStop": true,
        "toolCallId": "toolu_1"
    }));
    let Some(AsyncTaskEvent::Task(task)) = spawned else {
        return Err(format!("expected a task, got {spawned:?}").into());
    };
    assert_eq!(task.id, "b1");
    assert_eq!(task.kind, "shell");
    assert!(task.can_stop);
    assert_eq!(task.state, BackgroundTaskState::Running);
    assert_eq!(tracker.autonomous_turn(), None);

    let renamed = tracker.apply(&json!({
        "sessionUpdate": "async_task_progress",
        "asyncTaskId": "b1",
        "description": "Waiting for build"
    }));
    assert!(matches!(
        renamed,
        Some(AsyncTaskEvent::Task(ref task)) if task.name == "Waiting for build"
    ));
    // A beat with only a summary changes nothing we show.
    let beat =
        json!({ "sessionUpdate": "async_task_progress", "asyncTaskId": "b1", "summary": "…" });
    assert_eq!(tracker.apply(&beat), None);

    let ended = tracker.apply(&json!({
        "sessionUpdate": "async_task_state_update",
        "asyncTaskId": "b1",
        "state": "completed",
        "summary": "exit 0"
    }));
    assert!(matches!(
        ended,
        Some(AsyncTaskEvent::Task(ref task)) if task.state == BackgroundTaskState::Completed
    ));
    // Late duplicates of a finished task are dropped.
    let late = json!({ "sessionUpdate": "async_task_state_update", "asyncTaskId": "b1", "state": "stopped" });
    assert_eq!(tracker.apply(&late), None);
    Ok(())
}

#[test]
fn autonomous_turn_starts_names_its_cause_and_ends() {
    let mut tracker = AsyncTaskTracker::default();
    let started = tracker.apply(&json!({
        "sessionUpdate": "async_task_spawned",
        "asyncTaskId": "autonomous-turn-1",
        "name": "Claude is working",
        "taskType": "turn",
        "description": "Claude Code started a turn without a prompt.",
        "showInTranscript": false,
        "canStop": true
    }));
    assert_eq!(
        started,
        Some(AsyncTaskEvent::TurnStarted(AutonomousTurnCause::Unknown))
    );
    assert_eq!(tracker.autonomous_turn(), Some("autonomous-turn-1"));

    let cause = tracker.apply(&json!({
        "sessionUpdate": "async_task_progress",
        "asyncTaskId": "autonomous-turn-1",
        "description": "A scheduled wakeup fired (set for 2026-12-06T20:36:00.000Z)."
    }));
    assert_eq!(
        cause,
        Some(AsyncTaskEvent::TurnStarted(
            AutonomousTurnCause::ScheduledWakeup
        ))
    );

    let ended = tracker.apply(&json!({
        "sessionUpdate": "async_task_state_update",
        "asyncTaskId": "autonomous-turn-1",
        "state": "completed"
    }));
    assert_eq!(
        ended,
        Some(AsyncTaskEvent::TurnEnded(BackgroundTaskState::Completed))
    );
    assert_eq!(tracker.autonomous_turn(), None);
    assert_eq!(
        autonomous_stop_reason(BackgroundTaskState::Completed),
        "end_turn"
    );
    assert_eq!(
        autonomous_stop_reason(BackgroundTaskState::Stopped),
        "cancelled"
    );
    assert_eq!(autonomous_stop_reason(BackgroundTaskState::Failed), "error");
}

#[test]
fn ignores_other_updates_and_unknown_tasks() {
    let mut tracker = AsyncTaskTracker::default();
    let chunk = json!({ "sessionUpdate": "agent_message_chunk", "content": { "text": "hi" } });
    assert_eq!(tracker.apply(&chunk), None);
    let unknown = json!({ "sessionUpdate": "async_task_state_update", "asyncTaskId": "x", "state": "running" });
    assert_eq!(tracker.apply(&unknown), None);
    let no_id = json!({ "sessionUpdate": "async_task_spawned", "taskType": "shell" });
    assert_eq!(tracker.apply(&no_id), None);
}

#[test]
fn schedule_wakeup_call_sets_a_wakeup_from_its_result() {
    let mut tracker = WakeupTracker::default();
    let now = epoch(50_000);

    let mut started = tool("toolu_w", ToolCallStatus::Pending);
    let opened = json!({
        "sessionUpdate": "tool_call",
        "toolCallId": "toolu_w",
        "name": "ScheduleWakeup",
        "status": "pending",
        "kind": "other"
    });
    assert_eq!(tracker.observe(&opened, &mut started, now), None);
    assert_eq!(started.name, "Schedule wake-up");
    assert_eq!(started.output, None);

    let mut refined = tool("toolu_w", ToolCallStatus::Running);
    let input = json!({
        "sessionUpdate": "tool_call_update",
        "toolCallId": "toolu_w",
        "rawInput": { "delaySeconds": 1200, "reason": "check CI", "prompt": "/loop" }
    });
    assert_eq!(tracker.observe(&input, &mut refined, now), None);
    assert_eq!(refined.summary, "check CI");

    let mut done = tool("toolu_w", ToolCallStatus::Completed);
    let result = json!({
        "sessionUpdate": "tool_call_update",
        "toolCallId": "toolu_w",
        "status": "completed",
        "rawOutput": [{ "type": "text", "text": "Next wakeup scheduled for 21:36:00 (in 1244s). The harness re-invokes you." }]
    });
    let change = tracker.observe(&result, &mut done, now);
    assert_eq!(
        change,
        Some(WakeupChange::Scheduled(ScheduledWakeup {
            at: epoch(51_244),
            reason: String::from("check CI"),
        }))
    );
    assert_eq!(done.output, None);
    assert_eq!(done.summary, "check CI");

    // The call is closed: later updates for it are not wake-up calls any more.
    let mut after = tool("toolu_w", ToolCallStatus::Completed);
    assert_eq!(tracker.observe(&result, &mut after, now), None);
}

#[test]
fn schedule_wakeup_stop_cancels_and_failed_call_sets_nothing() {
    let mut tracker = WakeupTracker::default();
    let now = epoch(0);
    let stop = json!({
        "sessionUpdate": "tool_call",
        "toolCallId": "toolu_s",
        "name": "ScheduleWakeup",
        "status": "completed",
        "rawInput": { "stop": true }
    });
    let mut call = tool("toolu_s", ToolCallStatus::Completed);
    assert_eq!(
        tracker.observe(&stop, &mut call, now),
        Some(WakeupChange::Cancelled)
    );
    assert_eq!(call.name, "Cancel wake-up");

    let failed = json!({
        "sessionUpdate": "tool_call",
        "toolCallId": "toolu_f",
        "name": "ScheduleWakeup",
        "rawInput": { "delaySeconds": 300 }
    });
    let mut call = tool("toolu_f", ToolCallStatus::Failed);
    assert_eq!(tracker.observe(&failed, &mut call, now), None);

    // Other tools pass through untouched.
    let bash = json!({ "sessionUpdate": "tool_call", "toolCallId": "toolu_b", "name": "Bash" });
    let mut call = tool("toolu_b", ToolCallStatus::Completed);
    assert_eq!(tracker.observe(&bash, &mut call, now), None);
    assert!(call.output.is_some());
}

#[test]
fn wakeup_delay_falls_back_to_the_clamped_request() {
    let now = epoch(0);
    let input = json!({ "delaySeconds": 10, "reason": " soon " });
    assert_eq!(
        wakeup_change(Some(&input), "scheduled", now),
        Some(WakeupChange::Scheduled(ScheduledWakeup {
            at: epoch(60),
            reason: String::from("soon"),
        }))
    );
    let fractional = json!({ "delaySeconds": 900.5 });
    assert!(matches!(
        wakeup_change(Some(&fractional), "", now),
        Some(WakeupChange::Scheduled(ScheduledWakeup { at, .. })) if at == epoch(900)
    ));
    assert_eq!(wakeup_change(None, "no delay here", now), None);
    assert_eq!(wakeup_change(Some(&json!({})), "(in abcs)", now), None);
    assert_eq!(delay_from_result("wake (in 75s) later"), Some(75));
    assert_eq!(delay_from_result("(in 75m)"), None);
}

#[test]
fn claude_sessions_append_the_wakeup_fallback_instruction() {
    let new = acp_session_params(ProviderId::Claude, "/repo", None);
    assert_eq!(
        new,
        json!({
            "cwd": "/repo",
            "mcpServers": [],
            "_meta": { "systemPrompt": { "append": WAKEUP_FALLBACK_INSTRUCTION } },
        })
    );
    let load = acp_session_params(ProviderId::Claude, "/repo", Some("abc"));
    assert_eq!(load.get("sessionId"), Some(&json!("abc")));
    assert_eq!(
        load.pointer("/_meta/systemPrompt/append"),
        Some(&json!(WAKEUP_FALLBACK_INSTRUCTION))
    );
}

#[test]
fn other_providers_get_plain_session_params() {
    let params = acp_session_params(ProviderId::Cursor, "/repo", Some("abc"));
    assert_eq!(
        params,
        json!({ "cwd": "/repo", "mcpServers": [], "sessionId": "abc" })
    );
}
