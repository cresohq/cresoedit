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
        subagent: None,
        parent_call_id: None,
        mcp: None,
    }
}

#[test]
fn declares_async_tasks_only_to_claude() {
    let claude = acp_client_capabilities(ProviderId::Claude, false);
    assert_eq!(
        claude.pointer("/_meta/jetbrains/air/capabilities"),
        Some(&json!(["asyncTasks"]))
    );
    assert_eq!(
        claude.pointer("/_meta/jetbrains/air/version"),
        Some(&json!(1))
    );
    assert_eq!(claude.pointer("/fs/readTextFile"), Some(&json!(false)));
    assert!(claude.get("session").is_none());
    assert!(
        acp_client_capabilities(ProviderId::Cursor, false)
            .get("_meta")
            .is_none()
    );
}

#[test]
fn declares_prompt_suggestions_only_when_enabled_and_supported() {
    let claude_on = acp_client_capabilities(ProviderId::Claude, true);
    assert_eq!(
        claude_on.pointer("/session/promptSuggestions"),
        Some(&json!({}))
    );
    let claude_off = acp_client_capabilities(ProviderId::Claude, false);
    assert!(claude_off.get("session").is_none());
    for provider in crate::ALL_PROVIDERS {
        if !provider.supports_prompt_suggestions() {
            assert!(
                acp_client_capabilities(provider, true)
                    .get("session")
                    .is_none(),
                "{provider} should not advertise promptSuggestions"
            );
        }
    }
}

#[test]
fn subscribes_to_copilots_subagent_events() {
    let copilot = acp_client_capabilities(ProviderId::Copilot, false);
    assert_eq!(
        copilot.get("_meta"),
        Some(&json!({ "github.com/copilot": {
            "events": ["subagent.started", "subagent.completed", "subagent.failed"],
        } }))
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
fn wakeup_from_a_delay_just_short_of_a_full_minute_is_rounded_up() {
    // 16:24:00 UTC is 59_040 s after the epoch; the call completes 0.4 s after 16:13:00.
    let now = epoch(58_380) + Duration::from_millis(400);
    let at = |text: &str| match wakeup_change(Some(&json!({ "delaySeconds": 660 })), text, now) {
        Some(WakeupChange::Scheduled(wakeup)) => Some(wakeup.at),
        _ => None,
    };
    // `now + 659 s` is 16:23:59.4: without a clock time, it rounds up to the whole second.
    assert_eq!(at("Wakes later (in 659s)."), Some(epoch(59_040)));
    // The requested delay is rounded up the same way.
    assert_eq!(at("scheduled"), Some(epoch(59_041)));
}

#[test]
fn wakeup_takes_the_seconds_of_the_clock_time_in_the_result() {
    let text = "Next wakeup scheduled for 16:24:00 (in 659s). The harness re-invokes you.";
    let at = |now: SystemTime| match wakeup_change(None, text, now) {
        Some(WakeupChange::Scheduled(wakeup)) => Some(wakeup.at),
        _ => None,
    };
    // Completed right away, a fraction later, or a second later: always 16:24:00 (59_040).
    assert_eq!(at(epoch(58_381)), Some(epoch(59_040)));
    assert_eq!(
        at(epoch(58_380) + Duration::from_millis(100)),
        Some(epoch(59_040))
    );
    assert_eq!(
        at(epoch(58_380) + Duration::from_millis(900)),
        Some(epoch(59_040))
    );
    assert_eq!(
        at(epoch(58_382) + Duration::from_millis(500)),
        Some(epoch(59_040))
    );
    // A clock time far off the delay does not move the wake-up.
    assert_eq!(at(epoch(58_400)), Some(epoch(59_059)));

    assert_eq!(clock_seconds_from_result(text), Some(0));
    assert_eq!(
        clock_seconds_from_result("scheduled for 09:05:37"),
        Some(37)
    );
    assert_eq!(clock_seconds_from_result("scheduled for 9:05:37"), None);
    assert_eq!(clock_seconds_from_result("scheduled for 09:05:61"), None);
    assert_eq!(clock_seconds_from_result("scheduled for 09:05"), None);
    assert_eq!(clock_seconds_from_result("(in 75s)"), None);
}

#[test]
fn claude_sessions_append_the_wakeup_fallback_instruction() {
    let new = acp_session_params(ProviderId::Claude, "/repo", None, false, false, &[]);
    assert_eq!(
        new,
        json!({
            "cwd": "/repo",
            "mcpServers": [],
            "_meta": {
                "systemPrompt": { "append": WAKEUP_FALLBACK_INSTRUCTION },
                "claudeCode": {
                    "emitRawSDKMessages": [
                        { "type": "system", "subtype": "task_started" },
                        { "type": "system", "subtype": "task_updated" },
                        { "type": "system", "subtype": "task_notification" },
                    ],
                    "options": { "promptSuggestions": false },
                },
            },
        })
    );
    let with_suggestions = acp_session_params(ProviderId::Claude, "/repo", None, false, true, &[]);
    assert!(
        with_suggestions
            .pointer("/_meta/claudeCode/options")
            .is_none()
    );
    let load = acp_session_params(ProviderId::Claude, "/repo", Some("abc"), false, false, &[]);
    assert_eq!(load.get("sessionId"), Some(&json!("abc")));
    assert_eq!(
        load.pointer("/_meta/systemPrompt/append"),
        Some(&json!(WAKEUP_FALLBACK_INSTRUCTION))
    );
    assert_eq!(
        load.pointer("/_meta/claudeCode"),
        new.pointer("/_meta/claudeCode")
    );
}

#[test]
fn delegation_guidance_is_appended_to_claudes_system_prompt_only() {
    let mut claude =
        acp_session_params(ProviderId::Claude, "/repo", Some("abc"), false, false, &[]);
    append_system_instructions(&mut claude, ProviderId::Claude, Some("Use delegate_task."));
    assert_eq!(
        claude.pointer("/_meta/systemPrompt/append"),
        Some(&json!(format!(
            "{WAKEUP_FALLBACK_INSTRUCTION}\n\nUse delegate_task."
        )))
    );
    let mut cursor = acp_session_params(ProviderId::Cursor, "/repo", None, false, false, &[]);
    let before = cursor.clone();
    append_system_instructions(&mut cursor, ProviderId::Cursor, Some("Use delegate_task."));
    assert_eq!(cursor, before);
    let mut untouched = acp_session_params(ProviderId::Claude, "/repo", None, false, false, &[]);
    append_system_instructions(&mut untouched, ProviderId::Claude, None);
    assert_eq!(
        untouched.pointer("/_meta/systemPrompt/append"),
        Some(&json!(WAKEUP_FALLBACK_INSTRUCTION))
    );
}

#[test]
fn oneshot_claude_sessions_disable_the_built_in_tools() {
    let params = acp_session_params(ProviderId::Claude, "/repo", None, true, true, &[]);
    assert_eq!(
        params.pointer("/_meta/disableBuiltInTools"),
        Some(&json!(true))
    );
    assert_eq!(
        params.pointer("/_meta/claudeCode/options/promptSuggestions"),
        Some(&json!(false))
    );
    assert_eq!(
        params.pointer("/_meta/systemPrompt/append"),
        Some(&json!(WAKEUP_FALLBACK_INSTRUCTION))
    );
}

#[test]
fn other_providers_get_plain_session_params() {
    let params = acp_session_params(ProviderId::Cursor, "/repo", Some("abc"), true, true, &[]);
    assert_eq!(
        params,
        json!({ "cwd": "/repo", "mcpServers": [], "sessionId": "abc" })
    );
}

#[test]
fn sessions_pass_mcp_servers_except_oneshot_ones() {
    let server = crate::McpServer {
        key: String::from("notes"),
        command: String::from("/bin/notes"),
        args: vec![String::from("mcp")],
        env: vec![(String::from("TOKEN"), String::from("t"))],
        tool_timeout_secs: None,
    };
    let servers = [server];
    for session_id in [None, Some("abc")] {
        let params = acp_session_params(
            ProviderId::Cursor,
            "/repo",
            session_id,
            false,
            false,
            &servers,
        );
        assert_eq!(
            params.get("mcpServers"),
            Some(&json!([{
                "name": "notes",
                "command": "/bin/notes",
                "args": ["mcp"],
                "env": [{ "name": "TOKEN", "value": "t" }],
            }]))
        );
    }
    let oneshot = acp_session_params(ProviderId::Claude, "/repo", None, true, false, &servers);
    assert_eq!(oneshot.get("mcpServers"), Some(&json!([])));
}

fn spawn_shell(tracker: &mut AsyncTaskTracker, id: &str, extra: &Value) -> Option<BackgroundTask> {
    let mut update = json!({
        "sessionUpdate": "async_task_spawned",
        "asyncTaskId": id,
        "name": "npm run dev",
        "taskType": "shell",
        "description": "npm run dev",
        "canStop": true
    });
    if let (Some(object), Some(extra)) = (update.as_object_mut(), extra.as_object()) {
        object.extend(extra.clone());
    }
    match tracker.apply(&update) {
        Some(AsyncTaskEvent::Task(task)) => Some(task),
        _ => None,
    }
}

fn bash_result(call_id: &str, text: &str) -> (Value, ToolCallInfo) {
    let update = json!({
        "sessionUpdate": "tool_call_update",
        "toolCallId": call_id,
        "status": "completed",
        "_meta": { "claudeCode": { "toolName": "Bash" } },
        "content": [{ "type": "content", "content": { "type": "text", "text": text } }]
    });
    let mut info = tool(call_id, ToolCallStatus::Completed);
    info.summary = String::from("npm run dev");
    (update, info)
}

const BASH_BACKGROUND_RESULT: &str = "Command running in background with ID: b1. Output is being written to: /tmp/claude-501/p/s/tasks/b1.output. You will be notified when it completes.";

#[test]
fn shell_task_takes_the_output_file_from_its_updates() {
    let mut tracker = AsyncTaskTracker::default();
    let task = spawn_shell(
        &mut tracker,
        "b1",
        &json!({ "outputFilePath": "/tmp/tasks/b1.output" }),
    );
    assert_eq!(
        task.as_ref().and_then(BackgroundTask::followable_output),
        Some(std::path::Path::new("/tmp/tasks/b1.output"))
    );

    let task = spawn_shell(&mut tracker, "b2", &json!({}));
    assert_eq!(task.and_then(|task| task.output_file), None);
    let progress = tracker.apply(&json!({
        "sessionUpdate": "async_task_progress",
        "asyncTaskId": "b2",
        "outputFilePath": "/tmp/tasks/b2.output"
    }));
    assert!(matches!(
        progress,
        Some(AsyncTaskEvent::Task(ref task))
            if task.output_file.as_deref() == Some(std::path::Path::new("/tmp/tasks/b2.output"))
    ));
    // The same path again is nothing new.
    let again = json!({
        "sessionUpdate": "async_task_progress",
        "asyncTaskId": "b2",
        "outputFilePath": "/tmp/tasks/b2.output"
    });
    assert_eq!(tracker.apply(&again), None);
}

#[test]
fn shell_task_takes_the_output_file_from_a_later_bash_result() {
    let mut tracker = AsyncTaskTracker::default();
    assert!(spawn_shell(&mut tracker, "b1", &json!({})).is_some());
    let (update, info) = bash_result("toolu_1", BASH_BACKGROUND_RESULT);
    let events = tracker.observe_tool_result(&update, &info);
    assert!(matches!(
        events.as_slice(),
        [AsyncTaskEvent::Task(task)]
            if task.output_file.as_deref()
                == Some(std::path::Path::new("/tmp/claude-501/p/s/tasks/b1.output"))
    ));
    // A second result naming the same file changes nothing.
    assert_eq!(tracker.observe_tool_result(&update, &info), []);
}

#[test]
fn shell_task_takes_the_output_file_from_an_earlier_bash_result() {
    let mut tracker = AsyncTaskTracker::default();
    let (update, info) = bash_result("toolu_1", BASH_BACKGROUND_RESULT);
    assert_eq!(tracker.observe_tool_result(&update, &info), []);
    let task = spawn_shell(&mut tracker, "b1", &json!({}));
    assert_eq!(
        task.and_then(|task| task.output_file),
        Some(PathBuf::from("/tmp/claude-501/p/s/tasks/b1.output"))
    );
}

#[test]
fn other_results_name_no_output_file() {
    let mut tracker = AsyncTaskTracker::default();
    assert!(spawn_shell(&mut tracker, "b1", &json!({})).is_some());
    let (mut update, info) = bash_result("toolu_1", BASH_BACKGROUND_RESULT);
    // Another tool that happens to print such a path.
    if let Some(meta) = update.pointer_mut("/_meta/claudeCode/toolName") {
        *meta = json!("Read");
    }
    assert_eq!(tracker.observe_tool_result(&update, &info), []);
    // A running Bash call has no result yet.
    let (update, _) = bash_result("toolu_2", BASH_BACKGROUND_RESULT);
    let running = tool("toolu_2", ToolCallStatus::Running);
    assert_eq!(tracker.observe_tool_result(&update, &running), []);
    // An older Claude Code names no file.
    let (update, info) = bash_result("toolu_3", "Command running in background with ID: b1");
    assert_eq!(tracker.observe_tool_result(&update, &info), []);
}

#[test]
fn unclaimed_output_files_keep_the_newest() {
    let mut tracker = AsyncTaskTracker::default();
    for index in 0..=MAX_UNCLAIMED_OUTPUTS {
        let text = format!("Output is being written to: /tmp/tasks/old{index}.output.");
        let (update, info) = bash_result("toolu_old", &text);
        assert_eq!(tracker.observe_tool_result(&update, &info), []);
    }
    assert_eq!(tracker.unclaimed_outputs.len(), MAX_UNCLAIMED_OUTPUTS);
    let (update, info) = bash_result("toolu_1", BASH_BACKGROUND_RESULT);
    assert_eq!(tracker.observe_tool_result(&update, &info), []);
    let task = spawn_shell(&mut tracker, "b1", &json!({}));
    assert!(task.is_some_and(|task| task.output_file.is_some()));
    // The very first one was dropped to make room.
    let old = spawn_shell(&mut tracker, "old0", &json!({}));
    assert_eq!(old.and_then(|task| task.output_file), None);
}
