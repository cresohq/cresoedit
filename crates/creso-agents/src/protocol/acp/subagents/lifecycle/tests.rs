use std::fmt::Write as _;

use serde_json::{Value, json};

use super::*;
use crate::protocol::acp::mapping::map_session_update;
use crate::protocol::acp::subagents::{Route, SubagentRouter};
use crate::{
    AgentEvent, ProviderId, SubagentStatus, ToolCallEntry, ToolCallInfo, group_tool_calls,
};

/// The calls of a chat, fed like the ACP event loop does it.
struct Chat {
    router: SubagentRouter,
    calls: Vec<ToolCallInfo>,
}

impl Chat {
    fn new(provider: ProviderId) -> Self {
        let mut router = SubagentRouter::for_provider(provider);
        router.begin_turn();
        Self {
            router,
            calls: Vec::new(),
        }
    }

    /// The chat opened again: its cards are there, the agent's process is new.
    fn reopened(self, provider: ProviderId) -> Self {
        Self {
            calls: self.calls,
            ..Self::new(provider)
        }
    }

    fn show(&mut self, updates: impl IntoIterator<Item = ToolCallInfo>) {
        for incoming in updates {
            match self
                .calls
                .iter_mut()
                .find(|call| call.call_id == incoming.call_id)
            {
                Some(known) => known.merge_update(incoming),
                None => self.calls.push(incoming),
            }
        }
    }

    fn notify(&mut self, method: &str, params: &Value) {
        let report = self.router.lifecycle_notification(method, params);
        self.show(report);
        if method != "session/update" {
            return;
        }
        let parent = match self.router.route(params, "root") {
            Route::Main => None,
            Route::Child(launch) => {
                let works = self.router.child_works(&launch);
                self.show(works);
                Some(launch)
            }
            Route::Drop => return,
            Route::Launches(launches) => return self.show(launches),
        };
        if let Some(AgentEvent::ToolCallUpdated { mut tool_call, .. }) =
            map_session_update(1, "root", params)
        {
            if let Some(update) = params.get("update") {
                self.router.annotate(update, &mut tool_call);
            }
            tool_call.parent_call_id = parent;
            self.show([tool_call]);
        }
    }

    fn update(&mut self, update: &Value) {
        self.notify(
            "session/update",
            &json!({ "sessionId": "root", "update": update }),
        );
    }

    fn claude(&mut self, message: &Value) {
        self.notify(
            CLAUDE_MESSAGE_METHOD,
            &json!({ "sessionId": "root", "message": message }),
        );
    }

    fn copilot(&mut self, kind: &str, data: &Value) {
        self.notify(
            COPILOT_EVENT_METHOD,
            &json!({ "sessionId": "root", "agentId": "a1", "type": kind, "data": data }),
        );
    }

    fn end_turn(&mut self, finished: bool) {
        let ended = self.router.end_turn(finished);
        self.show(ended);
    }

    fn status(&self, launch_id: &str) -> Option<SubagentStatus> {
        group_tool_calls(&self.calls)
            .into_iter()
            .find_map(|entry| match entry {
                ToolCallEntry::Subagent {
                    launch, children, ..
                } if launch.call_id == launch_id => Some(crate::subagent_status(launch, &children)),
                _ => None,
            })
    }

    #[track_caller]
    fn expect(&self, step: &str, status: SubagentStatus) {
        assert_eq!(self.status("launch"), Some(status), "{step}");
    }
}

fn launch() -> Value {
    json!({ "sessionUpdate": "tool_call", "toolCallId": "launch", "title": "Count",
        "status": "pending", "rawInput": { "prompt": "p", "subagent_type": "Explore" },
        "_meta": { "claudeCode": { "toolName": "Agent" } } })
}

fn launch_ended(status: &str) -> Value {
    json!({ "sessionUpdate": "tool_call_update", "toolCallId": "launch", "status": status })
}

fn child(id: &str, status: &str) -> Value {
    json!({ "sessionUpdate": "tool_call", "toolCallId": id, "title": id, "status": status,
        "_meta": { "claudeCode": { "toolName": "Read", "parentToolUseId": "launch" } } })
}

fn started(call: &str, run: &str, background: bool) -> Value {
    json!({ "type": "system", "subtype": "task_started", "task_id": "a1", "tool_use_id": call,
        "run_id": run, "subagent_type": "Explore", "is_backgrounded": background })
}

fn ended(run: &str, status: &str) -> Value {
    json!({ "type": "system", "subtype": "task_notification", "task_id": "a1", "run_id": run,
        "status": status })
}

/// One letter per frame: the status of `launch` after each frame of a recording.
fn timeline(frames: &[Value], launch: &str) -> String {
    let mut chat = Chat::new(ProviderId::Claude);
    let mut line = String::new();
    for frame in frames {
        let method = frame.get("method").and_then(Value::as_str);
        chat.notify(
            method.unwrap_or_default(),
            frame.get("params").unwrap_or(&Value::Null),
        );
        let letter = match chat.status(launch) {
            None => '-',
            Some(SubagentStatus::Pending) => 'p',
            Some(SubagentStatus::Running) => 'r',
            Some(SubagentStatus::Completed) => 'C',
            Some(SubagentStatus::Stopped) => 'S',
            Some(_) => '?',
        };
        let _ = write!(line, "{letter}");
    }
    line
}

/// Two background subagents: the first ends and is resumed later, the second is stopped.
#[test]
fn recorded_claude_background_subagents_never_flicker() -> Result<(), Box<dyn std::error::Error>> {
    let frames: Vec<Value> = serde_json::from_str(include_str!(
        "../../../fixtures/acp/subagents/claude-background.json"
    ))?;
    let runs = |parts: &[(char, usize)]| -> String {
        parts
            .iter()
            .flat_map(|(letter, count)| std::iter::repeat_n(*letter, *count))
            .collect()
    };
    assert_eq!(
        timeline(&frames, "toolu_a"),
        runs(&[('p', 9), ('r', 16), ('C', 14), ('r', 8), ('C', 2)])
    );
    assert_eq!(
        timeline(&frames, "toolu_b"),
        runs(&[('-', 3), ('p', 7), ('r', 19), ('S', 20)])
    );
    Ok(())
}

#[test]
fn claude_background_subagent_runs_until_its_end_is_reported() {
    for (status, expected) in [
        ("completed", SubagentStatus::Completed),
        ("failed", SubagentStatus::Failed),
        ("stopped", SubagentStatus::Stopped),
    ] {
        let mut chat = Chat::new(ProviderId::Claude);
        chat.update(&launch());
        chat.claude(&started("launch", "r1", true));
        chat.update(&launch_ended("completed"));
        chat.expect("before the first call", SubagentStatus::Running);
        chat.update(&child("c1", "pending"));
        chat.update(&child("c1", "completed"));
        chat.expect("between two calls", SubagentStatus::Running);
        chat.update(&child("c2", "failed"));
        chat.end_turn(true);
        chat.expect("after the main turn", SubagentStatus::Running);
        chat.claude(&ended("r1", status));
        chat.expect(status, expected);
        chat.update(&launch_ended("completed"));
        chat.update(&child("c2", "completed"));
        chat.expect("late updates", expected);
    }
}

#[test]
fn the_order_of_start_and_launch_updates_does_not_matter() {
    let orders: [&[usize]; 4] = [&[0, 1, 2, 3], &[1, 0, 2, 3], &[1, 2, 0, 3], &[1, 2, 3, 0]];
    let steps = [
        (
            "session/update",
            json!({ "update": launch_ended("completed"), "sessionId": "root" }),
        ),
        ("", started("launch", "r1", true)),
        (
            "session/update",
            json!({ "update": child("c1", "completed"), "sessionId": "root" }),
        ),
        ("", ended("r1", "completed")),
    ];
    for order in orders {
        let mut chat = Chat::new(ProviderId::Claude);
        chat.update(&launch());
        for (method, params) in order.iter().filter_map(|index| steps.get(*index)) {
            if method.is_empty() {
                chat.claude(params);
            } else {
                chat.notify(method, params);
            }
        }
        chat.expect(&format!("{order:?}"), SubagentStatus::Completed);
    }
    // The report can even come before the launch itself.
    let mut chat = Chat::new(ProviderId::Claude);
    chat.claude(&started("launch", "r1", true));
    assert_eq!(chat.status("launch"), None);
    chat.update(&launch());
    chat.expect("launch after its report", SubagentStatus::Running);
}

#[test]
fn a_resumed_subagent_runs_again_on_its_card() {
    let mut chat = Chat::new(ProviderId::Claude);
    chat.update(&launch());
    chat.claude(&started("launch", "r1", true));
    chat.update(&launch_ended("completed"));
    chat.claude(&ended("r1", "completed"));
    chat.claude(&started("send", "r2", true));
    chat.expect("resumed", SubagentStatus::Running);
    chat.claude(&ended("r1", "completed"));
    chat.expect("late end of the first run", SubagentStatus::Running);
    chat.claude(&ended("r2", "completed"));
    chat.claude(&started("launch", "r1", true));
    chat.expect("late start of the first run", SubagentStatus::Completed);
    chat.claude(
        &json!({ "subtype": "task_updated", "task_id": "a1", "run_id": "r2",
        "patch": { "status": "running" } }),
    );
    chat.expect("resumed without a start", SubagentStatus::Running);
    chat.claude(&ended("r2b", "completed"));
    chat.expect("end of a run without a start", SubagentStatus::Completed);

    // In a new process the first call of the subagent tells which card it is.
    let mut chat = chat.reopened(ProviderId::Claude);
    chat.claude(&started("send", "r3", true));
    chat.expect("not matched yet", SubagentStatus::Completed);
    chat.update(&child("c9", "pending"));
    chat.expect("matched", SubagentStatus::Running);
    chat.update(&child("c9", "completed"));
    chat.claude(&ended("r3", "failed"));
    chat.expect("ended after reopening", SubagentStatus::Failed);
}

#[test]
fn a_foreground_subagent_follows_its_launch_call() {
    let mut chat = Chat::new(ProviderId::Claude);
    chat.update(&launch());
    chat.claude(&started("launch", "r1", false));
    chat.update(&child("c1", "completed"));
    chat.claude(&ended("r1", "completed"));
    chat.expect("its launch is open", SubagentStatus::Running);
    chat.update(&launch_ended("completed"));
    chat.expect("its launch is done", SubagentStatus::Completed);

    // Moved to the background while it works.
    let mut chat = Chat::new(ProviderId::Claude);
    chat.update(&launch());
    chat.claude(&started("launch", "r1", false));
    chat.claude(&json!({ "subtype": "task_updated", "task_id": "a1",
        "patch": { "is_backgrounded": true } }));
    chat.update(&launch_ended("completed"));
    chat.expect("moved", SubagentStatus::Running);
}

#[test]
fn a_failed_launch_and_a_shell_task_start_no_subagent() {
    let mut chat = Chat::new(ProviderId::Claude);
    chat.update(&launch());
    chat.claude(&started("launch", "r1", true));
    chat.update(&launch_ended("failed"));
    chat.expect("failed launch", SubagentStatus::Failed);

    let shell = json!({ "subtype": "task_started", "task_id": "b1", "tool_use_id": "bash",
        "task_type": "local_bash", "is_backgrounded": true });
    assert_eq!(
        Signal::parse(CLAUDE_MESSAGE_METHOD, &json!({ "message": shell })),
        None
    );
}

#[test]
fn copilot_events_end_a_background_launch() {
    let answer = json!({ "sessionUpdate": "tool_call_update", "toolCallId": "launch",
        "status": "completed",
        "rawOutput": { "content": "Agent started in background with agent_id: a1." } });
    let call = json!({ "toolCallId": "launch", "executionMode": "background" });
    for (kind, cancelled, expected) in [
        ("subagent.completed", false, SubagentStatus::Completed),
        ("subagent.completed", true, SubagentStatus::Stopped),
        ("subagent.failed", false, SubagentStatus::Failed),
    ] {
        let mut chat = Chat::new(ProviderId::Copilot);
        chat.update(&launch());
        chat.copilot("subagent.started", &call);
        chat.update(&answer);
        chat.end_turn(true);
        chat.expect("after the turn", SubagentStatus::Running);
        chat.copilot(
            kind,
            &json!({ "toolCallId": "launch", "cancelled": cancelled }),
        );
        chat.expect(kind, expected);
    }
    // Started in the foreground, and moved to the background by its answer.
    for (ends_first, expected) in [
        (false, SubagentStatus::Running),
        (true, SubagentStatus::Completed),
    ] {
        let mut chat = Chat::new(ProviderId::Copilot);
        chat.update(&launch());
        chat.copilot("subagent.started", &json!({ "toolCallId": "launch" }));
        if ends_first {
            chat.copilot("subagent.completed", &json!({}));
        }
        chat.update(&answer);
        chat.end_turn(true);
        chat.expect(&format!("moved, ended first: {ends_first}"), expected);
        chat.copilot("subagent.completed", &json!({}));
        chat.expect("moved, ended", SubagentStatus::Completed);
    }
    // A version without the events.
    let mut chat = Chat::new(ProviderId::Copilot);
    chat.update(&launch());
    chat.update(&answer);
    chat.expect("no events", SubagentStatus::Running);
    chat.end_turn(true);
    chat.expect("no events, turn over", SubagentStatus::Completed);
}

#[test]
fn qwen_reports_the_end_of_a_background_launch() {
    let answer = json!({ "sessionUpdate": "tool_call_update", "toolCallId": "launch",
        "status": "completed", "content": [{ "type": "content", "content": {
            "type": "text", "text": "Background agent launched successfully.\nID: a1" } }] });
    let notice = json!({ "sessionUpdate": "agent_message_chunk",
        "content": { "type": "text", "text": "" },
        "_meta": { "backgroundTask": { "taskId": "a1", "toolUseId": "launch",
            "kind": "agent", "status": "completed" } } });
    let mut chat = Chat::new(ProviderId::Qwen);
    chat.update(&launch());
    chat.update(&answer);
    chat.end_turn(true);
    chat.expect("after the turn", SubagentStatus::Running);
    chat.update(&notice);
    chat.expect("after the notice", SubagentStatus::Completed);
    chat.update(&answer);
    chat.expect("repeated answer", SubagentStatus::Completed);
}

/// Antigravity, Cursor, and `OpenCode` answer the launch at once and report no end.
#[test]
fn a_launch_without_a_reported_end_runs_until_the_turn_ends() {
    for (provider, output) in [
        (ProviderId::Antigravity, json!(null)),
        (ProviderId::Cursor, json!({ "isBackground": true })),
        (
            ProviderId::OpenCode,
            json!({ "metadata": { "status": "running" } }),
        ),
    ] {
        for (finished, expected) in [
            (true, SubagentStatus::Completed),
            (false, SubagentStatus::Stopped),
        ] {
            let mut chat = Chat::new(provider);
            let mut answer = launch_ended("completed");
            if let Some(answer) = answer.as_object_mut() {
                answer.insert(String::from("rawOutput"), output.clone());
            }
            chat.update(&launch());
            chat.update(&answer);
            chat.expect(&format!("{provider:?} answered"), SubagentStatus::Running);
            chat.end_turn(finished);
            chat.expect(&format!("{provider:?} turn over"), expected);
            chat.update(&answer);
            chat.expect(&format!("{provider:?} late answer"), expected);

            chat.router.begin_turn();
            chat.update(&child("c1", "completed"));
            chat.expect(
                &format!("{provider:?} works again"),
                SubagentStatus::Running,
            );
            chat.end_turn(true);
            chat.expect(
                &format!("{provider:?} done again"),
                SubagentStatus::Completed,
            );
        }
    }
}
