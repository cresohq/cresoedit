use std::error::Error;

use serde_json::{Value, json};

use super::*;
use crate::ALL_PROVIDERS;

type TestResult = Result<(), Box<dyn Error>>;

const NO_TASKS: [BackgroundTask; 0] = [];
const NO_EVENTS: [(usize, BackgroundTask); 0] = [];

/// Session updates recorded from a real agent CLI, in the order they arrived.
fn frames(raw: &str) -> Result<Vec<Value>, serde_json::Error> {
    serde_json::from_str(raw)
}

/// Feeds every frame and collects what changed, with the index of the frame that caused it.
fn replay(tracker: &mut ShellTaskTracker, frames: &[Value]) -> Vec<(usize, BackgroundTask)> {
    frames
        .iter()
        .enumerate()
        .flat_map(|(index, frame)| {
            tracker
                .observe(frame)
                .into_iter()
                .map(move |task| (index, task))
        })
        .collect()
}

/// Copilot CLI 1.0.121: a detached background command, a foreground command, and the read of
/// the background command's exit that Copilot starts on its own after the turn.
#[test]
fn copilot_background_command_runs_until_its_exit_is_read() -> TestResult {
    let frames = frames(include_str!(
        "../../../fixtures/acp/copilot-background-shell.json"
    ))?;
    let mut tracker = ShellTaskTracker::for_provider(ProviderId::Copilot);
    let events = replay(&mut tracker, &frames);

    let [(started_at, started), (ended_at, ended)] = events.as_slice() else {
        return Err(format!("expected a start and an end: {events:?}").into());
    };
    assert_eq!(*started_at, 1);
    assert_eq!(started.id, "0");
    assert_eq!(started.name, "Start background sleep command");
    assert_eq!(started.description, "sleep 20; echo bg-done");
    assert_eq!(started.kind, BackgroundTask::SHELL_KIND);
    assert_eq!(started.state, BackgroundTaskState::Running);
    assert!(!started.can_stop);
    assert_eq!(started.output_file, None);

    // The foreground command (shell 1) exits in its own result and never becomes a task.
    assert_eq!(*ended_at, frames.len() - 1);
    assert_eq!(ended.id, "0");
    assert_eq!(ended.state, BackgroundTaskState::Completed);
    Ok(())
}

/// Copilot CLI 1.0.121: the agent stops its own background command with its stop tool.
#[test]
fn copilot_stop_tool_ends_the_task() -> TestResult {
    let frames = frames(include_str!(
        "../../../fixtures/acp/copilot-stop-background-shell.json"
    ))?;
    let mut tracker = ShellTaskTracker::for_provider(ProviderId::Copilot);
    let states: Vec<_> = replay(&mut tracker, &frames)
        .into_iter()
        .map(|(_, task)| (task.id, task.state))
        .collect();
    assert_eq!(
        states,
        [
            (String::from("0"), BackgroundTaskState::Running),
            (String::from("0"), BackgroundTaskState::Stopped),
        ]
    );
    Ok(())
}

#[test]
fn copilot_reading_a_running_shell_does_not_end_it() {
    let mut tracker = ShellTaskTracker::for_provider(ProviderId::Copilot);
    let start = json!({ "sessionUpdate": "tool_call", "toolCallId": "a", "kind": "execute",
        "rawInput": { "command": "npm run dev", "mode": "async" } });
    let started = json!({ "sessionUpdate": "tool_call_update", "toolCallId": "a",
        "status": "completed", "rawOutput": { "structuredContent": { "shellId": "3" } } });
    let read = json!({ "sessionUpdate": "tool_call", "toolCallId": "b", "kind": "read",
        "rawInput": { "shellId": "3", "delay": 0 } });
    let read_done = json!({ "sessionUpdate": "tool_call_update", "toolCallId": "b",
        "status": "completed", "rawOutput": { "structuredContent": { "shellId": "3" } } });
    assert_eq!(tracker.observe(&start), NO_TASKS);
    assert_eq!(tracker.observe(&started).len(), 1);
    assert_eq!(tracker.observe(&read), NO_TASKS);
    assert_eq!(tracker.observe(&read_done), NO_TASKS);

    let exit = json!({ "sessionUpdate": "tool_call_update", "toolCallId": "c",
        "status": "completed", "rawOutput": { "contents": [
            { "type": "shell_exit", "shellId": "3", "exitCode": 1 } ] } });
    let ended = tracker.observe(&exit);
    let states: Vec<_> = ended.iter().map(|task| task.state).collect();
    assert_eq!(states, [BackgroundTaskState::Failed]);
}

#[test]
fn copilot_async_command_done_within_its_wait_is_no_task() {
    let mut tracker = ShellTaskTracker::for_provider(ProviderId::Copilot);
    let start = json!({ "sessionUpdate": "tool_call", "toolCallId": "a", "kind": "execute",
        "rawInput": { "command": "ls", "mode": "async" } });
    let done = json!({ "sessionUpdate": "tool_call_update", "toolCallId": "a",
        "status": "completed", "rawOutput": {
            "structuredContent": { "shellId": "5" },
            "contents": [{ "type": "shell_exit", "shellId": "5", "exitCode": 0 }] } });
    assert_eq!(tracker.observe(&start), NO_TASKS);
    assert_eq!(tracker.observe(&done), NO_TASKS);
}

#[test]
fn failed_start_leaves_nothing_pending() {
    let mut tracker = ShellTaskTracker::for_provider(ProviderId::Copilot);
    let start = json!({ "sessionUpdate": "tool_call", "toolCallId": "a", "kind": "execute",
        "rawInput": { "command": "ls", "mode": "async" } });
    let failed = json!({ "sessionUpdate": "tool_call_update", "toolCallId": "a",
        "status": "failed" });
    tracker.observe(&start);
    tracker.observe(&failed);
    assert_eq!(tracker.pending.len(), 0);
}

#[test]
fn pending_calls_are_bounded() {
    let mut tracker = ShellTaskTracker::for_provider(ProviderId::Copilot);
    for index in 0..(MAX_PENDING_CALLS + 10) {
        let start = json!({ "sessionUpdate": "tool_call", "toolCallId": format!("call-{index}"),
            "rawInput": { "command": "sleep 1", "mode": "async" } });
        tracker.observe(&start);
    }
    assert_eq!(tracker.pending.len(), MAX_PENDING_CALLS);
}

/// Qwen Code 0.29.4, rebuilt from its ACP code (`createTranscriptToolCallStartUpdate`,
/// `createTranscriptToolCallResultUpdate`, `#emitBackgroundNotificationDisplay`): no Qwen login
/// was available to record a live session.
#[test]
fn qwen_background_command_ends_with_its_notice() -> TestResult {
    let frames = frames(include_str!(
        "../../../fixtures/acp/qwen-background-shell.json"
    ))?;
    let mut tracker = ShellTaskTracker::for_provider(ProviderId::Qwen);
    let events = replay(&mut tracker, &frames);
    let [(_, started), (ended_at, ended)] = events.as_slice() else {
        return Err(format!("expected a start and an end: {events:?}").into());
    };
    assert_eq!(started.id, "call_bg_1");
    assert_eq!(started.name, "Start the dev server");
    assert_eq!(started.description, "npm run dev");
    assert_eq!(started.state, BackgroundTaskState::Running);
    assert_eq!(*ended_at, frames.len() - 1);
    assert_eq!(ended.id, "call_bg_1");
    assert_eq!(ended.state, BackgroundTaskState::Completed);
    assert_eq!(tracker.shell_ids.len(), 0);
    Ok(())
}

#[test]
fn qwen_notice_matches_by_shell_id_and_maps_cancel() {
    let mut tracker = ShellTaskTracker::for_provider(ProviderId::Qwen);
    let start = json!({ "sessionUpdate": "tool_call", "toolCallId": "q1",
        "rawInput": { "command": "make watch", "is_background": true } });
    let started = json!({ "sessionUpdate": "tool_call_update", "toolCallId": "q1",
        "status": "completed", "rawOutput": "Background shell bg_9 started." });
    tracker.observe(&start);
    let names: Vec<_> = tracker
        .observe(&started)
        .into_iter()
        .map(|task| task.name)
        .collect();
    assert_eq!(names, ["make watch"]);

    let monitor = json!({ "sessionUpdate": "agent_message_chunk", "_meta": { "backgroundTask": {
        "taskId": "bg_9", "status": "completed", "kind": "monitor" } } });
    assert_eq!(tracker.observe(&monitor), NO_TASKS);
    let cancelled = json!({ "sessionUpdate": "agent_message_chunk", "_meta": { "backgroundTask": {
        "taskId": "bg_9", "status": "cancelled", "kind": "shell" } } });
    let ended: Vec<_> = tracker
        .observe(&cancelled)
        .into_iter()
        .map(|task| (task.id, task.state))
        .collect();
    assert_eq!(ended, [(String::from("q1"), BackgroundTaskState::Stopped)]);
}

/// Cursor CLI 2026.12.04: the background command's result (`exitCode: 0`, empty output) looks
/// exactly like a quick foreground command, and nothing reports its end.
#[test]
fn cursor_reports_no_background_commands() -> TestResult {
    let frames = frames(include_str!(
        "../../../fixtures/acp/cursor-background-shell.json"
    ))?;
    let mut tracker = ShellTaskTracker::for_provider(ProviderId::Cursor);
    assert_eq!(replay(&mut tracker, &frames), NO_EVENTS);
    Ok(())
}

#[test]
fn only_copilot_and_qwen_get_a_tracker() {
    for provider in ALL_PROVIDERS {
        let tracked = ShellTaskTracker::for_provider(provider).dialect.is_some();
        assert_eq!(
            tracked,
            matches!(provider, ProviderId::Copilot | ProviderId::Qwen),
            "{provider:?}"
        );
    }
}

#[test]
fn foreign_frames_change_nothing() -> TestResult {
    // Copilot updates replayed into a Qwen tracker and the other way round.
    let copilot = frames(include_str!(
        "../../../fixtures/acp/copilot-background-shell.json"
    ))?;
    let qwen = frames(include_str!(
        "../../../fixtures/acp/qwen-background-shell.json"
    ))?;
    let mut qwen_tracker = ShellTaskTracker::for_provider(ProviderId::Qwen);
    assert_eq!(replay(&mut qwen_tracker, &copilot), NO_EVENTS);
    let mut copilot_tracker = ShellTaskTracker::for_provider(ProviderId::Copilot);
    assert_eq!(replay(&mut copilot_tracker, &qwen), NO_EVENTS);
    Ok(())
}

#[test]
fn copilot_exit_in_a_failed_result_still_ends_the_task() {
    let mut tracker = ShellTaskTracker::for_provider(ProviderId::Copilot);
    let start = json!({ "sessionUpdate": "tool_call", "toolCallId": "a", "kind": "execute",
        "rawInput": { "command": "make", "mode": "async" } });
    let started = json!({ "sessionUpdate": "tool_call_update", "toolCallId": "a",
        "status": "completed", "rawOutput": { "structuredContent": { "shellId": "4" } } });
    tracker.observe(&start);
    tracker.observe(&started);
    let failed_read = json!({ "sessionUpdate": "tool_call_update", "toolCallId": "b",
        "status": "failed", "rawOutput": { "contents": [
            { "type": "shell_exit", "shellId": "4", "exitCode": 0 } ] } });
    let ended: Vec<_> = tracker
        .observe(&failed_read)
        .into_iter()
        .map(|task| task.state)
        .collect();
    assert_eq!(ended, [BackgroundTaskState::Completed]);
}
