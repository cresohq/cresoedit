use std::error::Error;
use std::path::PathBuf;

use serde_json::{Value, json};

use super::*;
use crate::ALL_PROVIDERS;

type TestResult = Result<(), Box<dyn Error>>;

const SESSION: &str = "01a26d06-e988-7413-ba9d-fea746ef8e49";
const KILLED_TASK: &str = "e1740da0-a969-4f13-bcc0-1acda3813ee9";

/// JSON-RPC messages recorded from `grok agent stdio` (1.0.106), in the order they went over
/// the wire: notifications from Grok, the client's kill request, and Grok's answer to it.
fn frames(raw: &str) -> Result<Vec<Value>, serde_json::Error> {
    serde_json::from_str(raw)
}

/// Feeds every notification and collects what changed, with the index of the frame that caused it.
fn replay(tracker: &mut GrokTaskTracker, frames: &[Value]) -> Vec<(usize, BackgroundTask)> {
    frames
        .iter()
        .enumerate()
        .filter_map(|(index, frame)| {
            let method = frame.get("method")?.as_str()?;
            let params = frame.get("params")?;
            tracker.observe(method, params).map(|task| (index, task))
        })
        .collect()
}

fn method_index(frames: &[Value], method: &str, nth: usize) -> Option<usize> {
    frames
        .iter()
        .enumerate()
        .filter(|(_, frame)| frame.get("method").and_then(Value::as_str) == Some(method))
        .nth(nth)
        .map(|(index, _)| index)
}

/// A background command, a foreground command, and the end of the background command.
#[test]
fn background_command_runs_until_grok_reports_its_end() -> TestResult {
    let frames = frames(include_str!(
        "../../../fixtures/acp/grok-background-shell.json"
    ))?;
    let mut tracker = GrokTaskTracker::for_provider(ProviderId::Grok);
    let events = replay(&mut tracker, &frames);

    let [(started_at, started), (ended_at, ended)] = events.as_slice() else {
        return Err(format!("expected a start and an end: {events:?}").into());
    };
    assert_eq!(
        Some(*started_at),
        method_index(&frames, TASK_BACKGROUNDED_METHOD, 0)
    );
    assert_eq!(started.id, "9ba83bd1-4f36-4f93-a397-285333465e33");
    assert_eq!(started.name, "Sleep six seconds then print bg-done");
    assert_eq!(started.description, "sleep 6 && echo bg-done");
    assert_eq!(started.kind, BackgroundTask::SHELL_KIND);
    assert_eq!(started.state, BackgroundTaskState::Running);
    assert!(started.can_stop);
    let output = PathBuf::from(
        "/Users/me/.grok/sessions/%2Ftmp%2Fgrok156%2Fproj/01a26d05-2111-7e62-89c3-aef6fa68b7b8/terminal/call-46b53b36-677c-45f3-8404-fc07ed4e32c4-0.log",
    );
    assert_eq!(started.output_file.as_ref(), Some(&output));

    // The foreground `echo fg-hello` in between never becomes a task.
    assert_eq!(
        Some(*ended_at),
        method_index(&frames, TASK_COMPLETED_METHOD, 0)
    );
    assert_eq!(ended.id, started.id);
    assert_eq!(ended.state, BackgroundTaskState::Completed);
    assert_eq!(ended.output_file, Some(output));
    assert_eq!(tracker.kill_params(&started.id, SESSION), None);
    Ok(())
}

/// Two background commands: one exits with code 3, the client kills the other.
#[test]
fn failed_and_killed_commands_end_with_their_state() -> TestResult {
    let frames = frames(include_str!(
        "../../../fixtures/acp/grok-stop-background-shell.json"
    ))?;
    let kill_at =
        method_index(&frames, TASK_KILL_METHOD, 0).ok_or("the fixture has no kill request")?;
    let mut tracker = GrokTaskTracker::for_provider(ProviderId::Grok);
    let before_kill = replay(&mut tracker, frames.get(..kill_at).ok_or("no frames")?);

    let names: Vec<_> = before_kill
        .iter()
        .map(|(_, task)| (task.description.as_str(), task.state))
        .collect();
    assert_eq!(
        names,
        [
            ("sleep 60", BackgroundTaskState::Running),
            ("sleep 3; exit 3", BackgroundTaskState::Running),
            ("sleep 3; exit 3", BackgroundTaskState::Failed),
        ]
    );

    // The request we send matches the one Grok accepted.
    let request = frames.get(kill_at).ok_or("no kill request")?;
    assert_eq!(
        tracker.kill_params(KILLED_TASK, "other-session"),
        request.get("params").cloned()
    );
    let answer = frames
        .get(kill_at + 1)
        .and_then(|frame| frame.get("result"))
        .ok_or("no kill answer")?;
    assert_eq!(tracker.kill_answered(KILLED_TASK, answer), Ok(None));

    let after_kill = replay(&mut tracker, frames.get(kill_at..).ok_or("no frames")?);
    let [(_, killed)] = after_kill.as_slice() else {
        return Err(format!("expected the killed command to end: {after_kill:?}").into());
    };
    assert_eq!(killed.id, KILLED_TASK);
    assert_eq!(killed.state, BackgroundTaskState::Stopped);
    Ok(())
}

/// A task Grok no longer knows ends here, as no `_x.ai/task_completed` follows.
#[test]
fn kill_of_an_unknown_task_ends_it() {
    let mut tracker = GrokTaskTracker::for_provider(ProviderId::Grok);
    tracker.observe(TASK_BACKGROUNDED_METHOD, &backgrounded("t1", "sleep 9"));
    // Recorded answer of Grok 1.0.106 for a task ID it does not know.
    let answer = json!({ "result": { "taskId": "t1", "outcome": "not_found" } });

    let ended = tracker.kill_answered("t1", &answer);

    assert!(matches!(
        ended,
        Ok(Some(BackgroundTask {
            state: BackgroundTaskState::Stopped,
            ..
        }))
    ));
    assert_eq!(tracker.kill_params("t1", SESSION), None);
}

/// Grok reports a refused kill in the result; the command keeps running.
#[test]
fn refused_kill_keeps_the_command() {
    let mut tracker = GrokTaskTracker::for_provider(ProviderId::Grok);
    tracker.observe(TASK_BACKGROUNDED_METHOD, &backgrounded("t1", "sleep 9"));
    // Recorded answer of Grok 1.0.106 for a session ID it does not know.
    let answer = json!({ "result": null, "error": "session not found" });

    assert_eq!(
        tracker.kill_answered("t1", &answer),
        Err(String::from("session not found"))
    );
    assert!(tracker.kill_params("t1", SESSION).is_some());
}

#[test]
fn a_task_without_its_own_session_is_killed_in_the_chat_session() {
    let mut tracker = GrokTaskTracker::for_provider(ProviderId::Grok);
    let mut params = backgrounded("t1", "sleep 9");
    if let Some(object) = params.as_object_mut() {
        object.remove("sessionId");
    }
    tracker.observe(TASK_BACKGROUNDED_METHOD, &params);

    assert_eq!(
        tracker.kill_params("t1", SESSION),
        Some(json!({ "sessionId": SESSION, "taskId": "t1" }))
    );
}

#[test]
fn repeated_or_non_shell_announcements_change_nothing() {
    let mut tracker = GrokTaskTracker::for_provider(ProviderId::Grok);
    assert!(
        tracker
            .observe(TASK_BACKGROUNDED_METHOD, &backgrounded("t1", "sleep 9"))
            .is_some()
    );
    assert_eq!(
        tracker.observe(TASK_BACKGROUNDED_METHOD, &backgrounded("t1", "sleep 9")),
        None
    );
    let mut subagent = backgrounded("t2", "review");
    if let Some(update) = subagent.get_mut("update").and_then(Value::as_object_mut) {
        update.insert(String::from("task_type"), json!("subagent"));
    }
    assert_eq!(tracker.observe(TASK_BACKGROUNDED_METHOD, &subagent), None);
    // The end of a task that was never announced is not shown.
    assert_eq!(
        tracker.observe(TASK_COMPLETED_METHOD, &completed("t3", &json!(0))),
        None
    );
}

#[test]
fn a_signal_without_a_kill_is_a_failure() {
    let mut tracker = GrokTaskTracker::for_provider(ProviderId::Grok);
    tracker.observe(TASK_BACKGROUNDED_METHOD, &backgrounded("t1", "sleep 9"));
    let mut params = completed("t1", &Value::Null);
    if let Some(snapshot) = params.pointer_mut("/update/task_snapshot") {
        snapshot["signal"] = json!("SIGSEGV");
    }

    let ended = tracker.observe(TASK_COMPLETED_METHOD, &params);

    assert_eq!(
        ended.map(|task| task.state),
        Some(BackgroundTaskState::Failed)
    );
}

#[test]
fn other_providers_pay_nothing() {
    for provider in ALL_PROVIDERS
        .iter()
        .copied()
        .filter(|provider| *provider != ProviderId::Grok)
    {
        let mut tracker = GrokTaskTracker::for_provider(provider);
        assert_eq!(
            tracker.observe(TASK_BACKGROUNDED_METHOD, &backgrounded("t1", "sleep 9")),
            None,
            "{provider:?}"
        );
        assert_eq!(tracker.kill_params("t1", SESSION), None);
        let refused = json!({ "result": null, "error": "nope" });
        assert_eq!(tracker.kill_answered("t1", &refused), Ok(None));
    }
}

fn backgrounded(task_id: &str, command: &str) -> Value {
    json!({
        "sessionId": SESSION,
        "update": {
            "sessionUpdate": "task_backgrounded",
            "task_id": task_id,
            "command": command,
            "description": "",
            "background_reason": "requested"
        }
    })
}

fn completed(task_id: &str, exit_code: &Value) -> Value {
    json!({
        "sessionId": SESSION,
        "update": {
            "sessionUpdate": "task_completed",
            "task_snapshot": {
                "task_id": task_id,
                "exit_code": exit_code,
                "signal": null,
                "explicitly_killed": false,
                "kind": "bash"
            }
        }
    })
}
