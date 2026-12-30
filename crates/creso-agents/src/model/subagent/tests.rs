use std::sync::Arc;

use super::*;
use crate::ChatMessage;

fn call(id: &str, status: ToolCallStatus) -> ToolCallInfo {
    ToolCallInfo {
        call_id: id.to_owned(),
        name: String::from("execute"),
        summary: id.to_owned(),
        output: None,
        status,
        touched_files: Vec::new(),
        subagent: None,
        parent_call_id: None,
        mcp: None,
    }
}

fn launch(id: &str, status: ToolCallStatus) -> ToolCallInfo {
    ToolCallInfo {
        subagent: Some(SubagentInfo {
            label: String::from("Explore"),
            ..SubagentInfo::default()
        }),
        ..call(id, status)
    }
}

fn child(id: &str, parent: &str, status: ToolCallStatus) -> ToolCallInfo {
    ToolCallInfo {
        parent_call_id: Some(parent.to_owned()),
        ..call(id, status)
    }
}

fn ids(entries: &[ToolCallEntry<'_>]) -> Vec<String> {
    entries
        .iter()
        .map(|entry| match entry {
            ToolCallEntry::Call { call, .. } => call.call_id.clone(),
            ToolCallEntry::Subagent {
                launch, children, ..
            } => {
                let kids: Vec<&str> = children.iter().map(|(_, c)| c.call_id.as_str()).collect();
                format!("{}[{}]", launch.call_id, kids.join(","))
            }
        })
        .collect()
}

#[test]
fn nests_children_under_their_launch_in_order() {
    let calls = vec![
        call("a", ToolCallStatus::Completed),
        launch("s1", ToolCallStatus::Running),
        launch("s2", ToolCallStatus::Running),
        child("c1", "s1", ToolCallStatus::Completed),
        child("c2", "s2", ToolCallStatus::Running),
        call("b", ToolCallStatus::Completed),
        child("c3", "s1", ToolCallStatus::Running),
    ];
    let entries = group_tool_calls(&calls);
    assert_eq!(ids(&entries), ["a", "s1[c1,c3]", "s2[c2]", "b"]);
}

#[test]
fn keeps_children_without_a_known_launch_top_level() {
    let calls = vec![
        child("c1", "elsewhere", ToolCallStatus::Completed),
        call("a", ToolCallStatus::Completed),
        child("self", "self", ToolCallStatus::Completed),
    ];
    assert_eq!(ids(&group_tool_calls(&calls)), ["c1", "a", "self"]);
}

#[test]
fn child_before_its_launch_stays_top_level() {
    let calls = vec![
        child("c1", "s1", ToolCallStatus::Completed),
        launch("s1", ToolCallStatus::Running),
    ];
    assert_eq!(ids(&group_tool_calls(&calls)), ["c1", "s1[]"]);
}

#[test]
fn nested_subagents_group_under_the_inner_launch() {
    let mut inner = launch("s2", ToolCallStatus::Running);
    inner.parent_call_id = Some(String::from("s1"));
    let calls = vec![
        launch("s1", ToolCallStatus::Running),
        inner,
        child("c", "s2", ToolCallStatus::Running),
    ];
    // The inner launch shows inside the outer block, and so do its calls.
    assert_eq!(ids(&group_tool_calls(&calls)), ["s1[s2,c]"]);
}

#[test]
fn status_prefers_the_reported_state() {
    let mut done = launch("s", ToolCallStatus::Running);
    if let Some(info) = done.subagent.as_mut() {
        info.state = Some(SubagentState::Completed);
    }
    assert_eq!(subagent_status(&done, &[]), SubagentStatus::Completed);
}

#[test]
fn a_stopped_subagent_shows_stopped_and_a_failed_one_failed() {
    // The launch call itself ends as failed either way; the reported state tells them apart.
    let mut ended = launch("s", ToolCallStatus::Failed);
    let cases = [
        (SubagentState::Stopped, SubagentStatus::Stopped),
        (SubagentState::Skipped, SubagentStatus::Skipped),
        (SubagentState::Failed, SubagentStatus::Failed),
        (SubagentState::Running, SubagentStatus::Running),
    ];
    for (state, shown) in cases {
        if let Some(info) = ended.subagent.as_mut() {
            info.state = Some(state);
        }
        assert_eq!(subagent_status(&ended, &[]), shown, "{state:?}");
    }
    // Without a reported state, a failed launch stays failed.
    if let Some(info) = ended.subagent.as_mut() {
        info.state = None;
    }
    assert_eq!(subagent_status(&ended, &[]), SubagentStatus::Failed);
}

#[test]
fn a_stopped_subagent_is_not_active() {
    let mut stopped = launch("s", ToolCallStatus::Running);
    if let Some(info) = stopped.subagent.as_mut() {
        info.state = Some(SubagentState::Stopped);
    }
    let messages = [message(1, vec![stopped])];
    assert_eq!(active_subagents(&messages).len(), 0);
}

#[test]
fn completed_launch_with_running_children_shows_running() {
    let launched = launch("s", ToolCallStatus::Completed);
    let running = child("c", "s", ToolCallStatus::Running);
    let done = child("d", "s", ToolCallStatus::Completed);
    assert_eq!(
        subagent_status(&launched, &[(1, &running)]),
        SubagentStatus::Running
    );
    assert_eq!(
        subagent_status(&launched, &[(1, &done)]),
        SubagentStatus::Completed
    );
}

#[test]
fn pending_launch_with_calls_shows_running() {
    let launched = launch("s", ToolCallStatus::Pending);
    let done = child("c", "s", ToolCallStatus::Completed);
    assert_eq!(subagent_status(&launched, &[]), SubagentStatus::Pending);
    assert_eq!(
        subagent_status(&launched, &[(1, &done)]),
        SubagentStatus::Running
    );
}

#[test]
fn pending_updates_keep_the_known_status() {
    let mut known = launch("s", ToolCallStatus::Completed);
    known.merge_update(ToolCallInfo {
        call_id: String::from("s"),
        subagent: Some(SubagentInfo {
            answer: Some(String::from("done")),
            ..SubagentInfo::default()
        }),
        ..ToolCallInfo::default()
    });
    assert_eq!(known.status, ToolCallStatus::Completed);
    assert_eq!(
        known.subagent.and_then(|info| info.answer).as_deref(),
        Some("done")
    );
}

#[test]
fn merge_keeps_known_fields_and_takes_new_ones() {
    let mut known = launch("s", ToolCallStatus::Running);
    let mut update = call("s", ToolCallStatus::Completed);
    update.summary = String::new();
    update.subagent = Some(SubagentInfo {
        answer: Some(String::from("3")),
        ..SubagentInfo::default()
    });
    known.merge_update(update);
    let info = known.subagent.clone().unwrap_or_default();
    assert_eq!(info.label, "Explore");
    assert_eq!(info.answer.as_deref(), Some("3"));
    assert_eq!(known.status, ToolCallStatus::Completed);
    assert_eq!(known.summary, "s");

    let mut plain = call("x", ToolCallStatus::Running);
    plain.merge_update(child("x", "s", ToolCallStatus::Completed));
    assert_eq!(plain.parent_call_id.as_deref(), Some("s"));
    plain.merge_update(call("x", ToolCallStatus::Completed));
    assert_eq!(plain.parent_call_id.as_deref(), Some("s"));
}

#[test]
fn old_tool_calls_deserialize_without_subagent_fields() -> Result<(), serde_json::Error> {
    let json = r#"{"call_id":"1","name":"read","summary":"Read a","output":null,
        "status":"Completed","touched_files":[]}"#;
    let parsed: ToolCallInfo = serde_json::from_str(json)?;
    assert!(parsed.subagent.is_none() && parsed.parent_call_id.is_none());
    let written = serde_json::to_string(&parsed)?;
    assert!(!written.contains("subagent") && !written.contains("parent_call_id"));
    Ok(())
}

#[test]
fn title_names_the_agent() {
    assert_eq!(SubagentInfo::default().title(), "Subagent");
    let info = SubagentInfo {
        label: String::from(" Explore "),
        ..SubagentInfo::default()
    };
    assert_eq!(info.title(), "Subagent · Explore");
}

fn message(id: u64, calls: Vec<ToolCallInfo>) -> Arc<ChatMessage> {
    Arc::new(ChatMessage {
        id,
        role: crate::ChatMessageRole::Assistant,
        text: String::new(),
        thinking: String::new(),
        tool_calls: calls,
        context_chips: Vec::new(),
        checkpoint: None,
        plan: None,
        is_streaming: false,
        created_at_secs: None,
        provider: None,
        answer_start: None,
    })
}

#[test]
fn late_subagent_updates_go_to_the_launch_message() {
    let mut messages = vec![
        message(1, vec![launch("s", ToolCallStatus::Running)]),
        message(2, vec![call("other", ToolCallStatus::Completed)]),
    ];
    let mut done = launch("s", ToolCallStatus::Completed);
    done.subagent = Some(SubagentInfo {
        state: Some(SubagentState::Completed),
        ..SubagentInfo::default()
    });
    assert!(place_in_launch_message(&mut messages, done).is_none());
    assert!(
        place_in_launch_message(&mut messages, child("c", "s", ToolCallStatus::Running)).is_none()
    );

    let first = messages
        .first()
        .map_or_else(Vec::new, |m| m.tool_calls.clone());
    assert_eq!(first.len(), 2);
    assert_eq!(
        first.first().map(|c| c.status),
        Some(ToolCallStatus::Completed)
    );
    assert_eq!(
        first
            .first()
            .and_then(|c| c.subagent.as_ref())
            .map(|i| i.label.as_str()),
        Some("Explore")
    );
    assert_eq!(messages.get(1).map(|m| m.tool_calls.len()), Some(1));

    // Calls outside any known subagent are left to the caller.
    let plain = call("x", ToolCallStatus::Running);
    assert_eq!(
        place_in_launch_message(&mut messages, plain.clone()),
        Some(plain)
    );
    let orphan = child("y", "unknown", ToolCallStatus::Running);
    assert_eq!(
        place_in_launch_message(&mut messages, orphan.clone()),
        Some(orphan)
    );
}

#[test]
fn split_keeps_plain_calls_apart_from_subagents() {
    let calls = vec![
        call("a", ToolCallStatus::Completed),
        launch("s1", ToolCallStatus::Running),
        child("c1", "s1", ToolCallStatus::Completed),
        call("b", ToolCallStatus::Running),
        launch("s2", ToolCallStatus::Completed),
        child("orphan", "elsewhere", ToolCallStatus::Completed),
    ];
    let split = split_tool_calls(&calls);
    let plain: Vec<(usize, &str)> = split
        .calls
        .iter()
        .map(|(index, call)| (*index, call.call_id.as_str()))
        .collect();
    assert_eq!(plain, [(0, "a"), (3, "b"), (5, "orphan")]);
    let blocks: Vec<(usize, &str, usize)> = split
        .subagents
        .iter()
        .map(|block| {
            (
                block.index,
                block.launch.call_id.as_str(),
                block.children.len(),
            )
        })
        .collect();
    assert_eq!(blocks, [(1, "s1", 1), (4, "s2", 0)]);
}

#[test]
fn split_without_subagents_keeps_every_call() {
    let calls = vec![
        call("a", ToolCallStatus::Completed),
        call("b", ToolCallStatus::Failed),
    ];
    let split = split_tool_calls(&calls);
    assert_eq!(split.calls.len(), 2);
    assert_eq!(split.subagents.len(), 0);
    assert_eq!(split_tool_calls(&[]), SplitToolCalls::default());
}

#[test]
fn active_subagents_lists_running_and_waiting_ones_across_messages() {
    let messages = vec![
        message(1, vec![call("plain", ToolCallStatus::Running)]),
        message(
            2,
            vec![
                launch("done", ToolCallStatus::Completed),
                launch("bg", ToolCallStatus::Completed),
                child("bg-call", "bg", ToolCallStatus::Running),
            ],
        ),
        message(
            3,
            vec![
                launch("queued", ToolCallStatus::Pending),
                launch("failed", ToolCallStatus::Failed),
                launch("live", ToolCallStatus::Running),
            ],
        ),
    ];
    let active: Vec<(u64, &str)> = active_subagents(&messages)
        .iter()
        .map(|active| (active.message_id, active.block.launch.call_id.as_str()))
        .collect();
    assert_eq!(active, [(2, "bg"), (3, "queued"), (3, "live")]);
    assert_eq!(active_subagents(messages.get(..1).unwrap_or(&[])).len(), 0);
}

#[test]
fn orphaned_subagents_stop_and_everything_else_stays() {
    let reported = |id: &str, state| ToolCallInfo {
        subagent: Some(SubagentInfo {
            state: Some(state),
            ..SubagentInfo::default()
        }),
        ..call(id, ToolCallStatus::Completed)
    };
    let mut own_run = reported("own", SubagentState::Running);
    if let Some(info) = own_run.subagent.as_mut() {
        info.agent = Some(String::from("codex"));
    }
    let mut messages = vec![
        message(1, vec![reported("done", SubagentState::Completed), own_run]),
        message(
            2,
            vec![
                reported("bg", SubagentState::Running),
                child("bg-read", "bg", ToolCallStatus::Completed),
                child("bg-bash", "bg", ToolCallStatus::Running),
                launch("plain", ToolCallStatus::Running),
            ],
        ),
    ];
    let untouched = messages.first().cloned();
    stop_orphaned_subagents(&mut messages);
    assert_eq!(messages.first(), untouched.as_ref());
    let calls: Vec<_> = messages
        .iter()
        .skip(1)
        .flat_map(|message| &message.tool_calls)
        .map(|call| {
            let state = call.subagent.as_ref().and_then(|info| info.state);
            (call.call_id.as_str(), call.status, state)
        })
        .collect();
    assert_eq!(
        calls,
        [
            (
                "bg",
                ToolCallStatus::Completed,
                Some(SubagentState::Stopped)
            ),
            ("bg-read", ToolCallStatus::Completed, None),
            ("bg-bash", ToolCallStatus::Failed, None),
            (
                "plain",
                ToolCallStatus::Failed,
                Some(SubagentState::Stopped)
            ),
        ]
    );
}
