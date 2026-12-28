use serde_json::{Value, json};

use super::*;
use crate::protocol::acp::mapping::map_session_update;
use crate::{
    AgentEvent, ProviderId, SubagentStatus, ToolCallEntry, group_tool_calls, subagent_status,
};

/// What the chat ends up with after replaying a fixture.
struct Replay {
    tools: Vec<ToolCallInfo>,
    text: String,
    thinking: String,
}

fn fixture(name: &str) -> Vec<Value> {
    let raw = match name {
        "claude" => include_str!("../../fixtures/acp/subagents/claude.json"),
        "opencode" => include_str!("../../fixtures/acp/subagents/opencode.json"),
        "copilot" => include_str!("../../fixtures/acp/subagents/copilot.json"),
        "antigravity" => include_str!("../../fixtures/acp/subagents/antigravity.json"),
        "cursor" => include_str!("../../fixtures/acp/subagents/cursor.json"),
        "grok" => include_str!("../../fixtures/acp/subagents/grok.json"),
        "qwen" => include_str!("../../fixtures/acp/subagents/qwen.json"),
        _ => "[]",
    };
    serde_json::from_str(raw).unwrap_or_default()
}

/// Mirrors the `session/update` branch of the ACP event loop.
fn replay(provider: ProviderId, frames: &[Value]) -> Replay {
    let mut router = SubagentRouter::for_provider(provider);
    let mut out = Replay {
        tools: Vec::new(),
        text: String::new(),
        thinking: String::new(),
    };
    for params in frames {
        let update = params.get("update").unwrap_or(params);
        let parent = match router.route(params, "root") {
            Route::Main => None,
            Route::Child(launch) => Some(launch),
            Route::Drop => continue,
            Route::Launches(launches) => {
                for tool in launches {
                    upsert(&mut out.tools, tool);
                }
                continue;
            }
        };
        match map_session_update(1, "root", params) {
            Some(AgentEvent::ToolCallUpdated { mut tool_call, .. }) => {
                router.annotate(update, &mut tool_call);
                tool_call.parent_call_id.clone_from(&parent);
                upsert(&mut out.tools, tool_call);
            }
            Some(AgentEvent::TextDelta { delta, .. }) if parent.is_none() => out.text += &delta,
            Some(AgentEvent::ThinkingDelta { delta, .. }) if parent.is_none() => {
                out.thinking += &delta;
            }
            _ => {}
        }
    }
    out
}

fn upsert(tools: &mut Vec<ToolCallInfo>, incoming: ToolCallInfo) {
    match tools
        .iter_mut()
        .find(|tool| tool.call_id == incoming.call_id)
    {
        Some(known) => known.merge_update(incoming),
        None => tools.push(incoming),
    }
}

/// The single subagent block: its launch and the IDs of its children.
fn only_block(tools: &[ToolCallInfo]) -> (ToolCallInfo, Vec<String>, SubagentStatus) {
    let entries = group_tool_calls(tools);
    let blocks: Vec<_> = entries
        .iter()
        .filter_map(|entry| match entry {
            ToolCallEntry::Subagent {
                launch, children, ..
            } => Some((
                (*launch).clone(),
                children.iter().map(|(_, c)| c.call_id.clone()).collect(),
                subagent_status(launch, children),
            )),
            ToolCallEntry::Call { .. } => None,
        })
        .collect();
    assert_eq!(blocks.len(), 1, "expected one subagent block in {tools:#?}");
    blocks.into_iter().next().unwrap_or_else(|| {
        (
            launch_update("missing", ToolCallStatus::Failed, SubagentInfo::default()),
            Vec::new(),
            SubagentStatus::Failed,
        )
    })
}

fn info(launch: &ToolCallInfo) -> SubagentInfo {
    launch.subagent.clone().unwrap_or_default()
}

#[test]
fn claude_groups_by_parent_tool_use_id_and_takes_the_handback() {
    let out = replay(ProviderId::Claude, &fixture("claude"));
    let (launch, children, status) = only_block(&out.tools);
    assert_eq!(launch.call_id, "toolu_launch");
    assert_eq!(children, ["toolu_bash"]);
    assert_eq!(status, SubagentStatus::Completed);
    let info = info(&launch);
    assert_eq!(info.label, "general-purpose");
    assert_eq!(info.task, "Count files in directory");
    assert_eq!(
        info.prompt.as_deref(),
        Some("List the files and count them.")
    );
    assert_eq!(info.answer.as_deref(), Some("Count: 3."));
    assert!(out.tools.iter().all(|tool| tool.call_id != "toolu_hand"));
    assert_eq!(out.text, "There are 3 files.");
}

#[test]
fn opencode_links_the_child_session() {
    let out = replay(ProviderId::OpenCode, &fixture("opencode"));
    let (launch, children, status) = only_block(&out.tools);
    assert_eq!(children, ["ses_child:call_a"]);
    // The launch answers at once; the block runs while its child does.
    assert_eq!(status, SubagentStatus::Running);
    assert_eq!(info(&launch).label, "explore");
    assert_eq!(info(&launch).task, "Count files in cwd");
    assert_eq!(out.text, "I'll spawn a subagent.The subagent is running.");
}

#[test]
fn copilot_keeps_subagent_text_out_of_the_reply_and_skips_failed_launches() {
    let out = replay(ProviderId::Copilot, &fixture("copilot"));
    let entries = group_tool_calls(&out.tools);
    let launches: Vec<&str> = entries
        .iter()
        .filter_map(|entry| match entry {
            ToolCallEntry::Subagent {
                launch, children, ..
            } if !children.is_empty() => Some(launch.call_id.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(launches, ["call_sub"]);
    let sub = out.tools.iter().find(|tool| tool.call_id == "call_sub");
    let sub_info = sub
        .and_then(|tool| tool.subagent.clone())
        .unwrap_or_default();
    assert_eq!(sub_info.label, "file-counter");
    assert_eq!(sub_info.answer.as_deref(), Some("Count: **3**"));
    assert_eq!(out.text, "There are 3 files.");
    assert_eq!(out.thinking, "");
}

#[test]
fn antigravity_links_call_prefixes_to_the_launch() {
    let out = replay(ProviderId::Antigravity, &fixture("antigravity"));
    let (launch, children, _) = only_block(&out.tools);
    assert_eq!(children, ["187e-child:call_157"]);
    assert_eq!(info(&launch).label, "Directory File Counter");
    assert_eq!(
        out.text,
        "Spawned a subagent. Waiting for its response.The subagent found 3 files."
    );
}

#[test]
fn prefixes_mean_nothing_for_other_providers() {
    let out = replay(ProviderId::Qwen, &fixture("antigravity"));
    let prefixed = out
        .tools
        .iter()
        .find(|tool| tool.call_id.starts_with("187e-child:"));
    assert!(prefixed.is_some_and(|tool| tool.parent_call_id.is_none()));
}

#[test]
fn cursor_task_is_a_block_without_children() {
    let out = replay(ProviderId::Cursor, &fixture("cursor"));
    let (launch, children, status) = only_block(&out.tools);
    assert_eq!(children, Vec::<String>::new());
    assert_eq!(status, SubagentStatus::Completed);
    assert_eq!(info(&launch).task, "Count directory files");
    assert_eq!(
        info(&launch).prompt.as_deref(),
        Some("Count the files in the current working directory.")
    );
}

#[test]
fn grok_child_session_fills_the_block_and_never_reaches_the_reply() {
    let out = replay(ProviderId::Grok, &fixture("grok"));
    let (launch, children, status) = only_block(&out.tools);
    assert_eq!(launch.call_id, "call-a590-0");
    assert_eq!(children, ["call-b368-0"]);
    assert_eq!(status, SubagentStatus::Completed);
    let info = info(&launch);
    assert_eq!(info.label, "general-purpose");
    assert_eq!(info.answer.as_deref(), Some("3"));
    assert_eq!(info.state, Some(SubagentState::Completed));
    assert_eq!(out.text, "I'll start a subagent.There are 3 files.");
    assert_eq!(out.thinking, "");
}

#[test]
fn qwen_groups_by_parent_tool_call_id_and_drops_progress() {
    let out = replay(ProviderId::Qwen, &fixture("qwen"));
    let (launch, children, _) = only_block(&out.tools);
    assert_eq!(children, ["call_ls"]);
    assert!(
        !launch
            .output
            .as_deref()
            .unwrap_or_default()
            .contains("Running tool")
    );
    assert_eq!(info(&launch).answer.as_deref(), Some("3"));
    assert_eq!(out.text, "There are 3 files.");
}

#[test]
fn unknown_child_sessions_are_dropped() {
    let mut router = SubagentRouter::default();
    let params = json!({
        "sessionId": "stranger",
        "update": { "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "x" } }
    });
    assert_eq!(router.route(&params, "root"), Route::Drop);
}

#[test]
fn two_copilot_subagents_link_in_launch_order() {
    let launch = |id: &str| {
        json!({ "sessionId": "root", "update": {
            "sessionUpdate": "tool_call", "toolCallId": id, "title": id, "status": "pending",
            "rawInput": { "prompt": "p", "agent_type": "explore" } } })
    };
    let child = |id: &str, agent: &str| {
        json!({ "sessionId": "root", "update": {
            "sessionUpdate": "tool_call", "toolCallId": id, "title": id, "status": "pending",
            "_meta": { "github.com/copilot": { "agentId": agent } } } })
    };
    let frames = [
        launch("l1"),
        launch("l2"),
        child("c1", "a1"),
        child("c2", "a2"),
        child("c3", "a1"),
    ];
    let out = replay(ProviderId::Copilot, &frames);
    let parent = |id: &str| {
        out.tools
            .iter()
            .find(|tool| tool.call_id == id)
            .and_then(|tool| tool.parent_call_id.clone())
    };
    assert_eq!(parent("c1").as_deref(), Some("l1"));
    assert_eq!(parent("c2").as_deref(), Some("l2"));
    assert_eq!(parent("c3").as_deref(), Some("l1"));
}

#[test]
fn launches_left_unlinked_at_turn_end_take_no_later_work() {
    let launch = json!({ "sessionId": "root", "update": {
        "sessionUpdate": "tool_call", "toolCallId": "old", "title": "spawn_subagent",
        "status": "pending", "rawInput": { "prompt": "p" } } });
    let spawned = json!({ "sessionId": "root", "update": {
        "sessionUpdate": "subagent_spawned", "child_session_id": "kid",
        "subagent_type": "general-purpose", "description": "Count files" } });
    let mut router = SubagentRouter::for_provider(ProviderId::Grok);
    let mut tool = ToolCallInfo {
        call_id: String::from("old"),
        ..ToolCallInfo::default()
    };
    assert_eq!(router.route(&launch, "root"), Route::Main);
    router.annotate(launch.pointer("/update").unwrap_or(&Value::Null), &mut tool);
    router.end_turn(true);

    // Without a launch to attach to, the spawn event becomes the block.
    let Route::Launches(updates) = router.route(&spawned, "root") else {
        return;
    };
    let block = updates.first().cloned().unwrap_or_default();
    assert_eq!(block.call_id, "subagent:kid");
    assert_eq!(
        block.subagent.map(|info| info.task).as_deref(),
        Some("Count files")
    );

    let child = json!({ "sessionId": "kid", "update": {
        "sessionUpdate": "tool_call", "toolCallId": "c", "title": "ls", "status": "pending" } });
    assert_eq!(
        router.route(&child, "root"),
        Route::Child(String::from("subagent:kid"))
    );
}

#[test]
fn grok_lifecycle_in_its_extension_notification_links_the_child_session() {
    let mut router = SubagentRouter::for_provider(ProviderId::Grok);
    let launch = json!({ "sessionId": "root", "update": {
        "sessionUpdate": "tool_call", "toolCallId": "spawn", "title": "spawn_subagent" } });
    let mut tool = ToolCallInfo {
        call_id: String::from("spawn"),
        ..ToolCallInfo::default()
    };
    router.annotate(launch.pointer("/update").unwrap_or(&Value::Null), &mut tool);
    let spawned = json!({ "sessionId": "root", "update": {
        "sessionUpdate": "subagent_spawned", "child_session_id": "kid",
        "subagent_type": "general-purpose" } });
    let updates = router.extension_notification(&spawned);
    assert_eq!(updates.first().map(|t| t.call_id.as_str()), Some("spawn"));
    let child = json!({ "sessionId": "kid", "update": {
        "sessionUpdate": "tool_call", "toolCallId": "c", "title": "ls" } });
    assert_eq!(
        router.route(&child, "root"),
        Route::Child(String::from("spawn"))
    );
    let other = json!({ "sessionId": "root", "update": { "sessionUpdate": "hook_execution" } });
    assert_eq!(router.extension_notification(&other), Vec::new());
}

#[test]
fn copilot_background_launch_links_its_agent_id() {
    let frames = [
        json!({ "sessionId": "root", "update": {
            "sessionUpdate": "tool_call", "toolCallId": "first", "title": "Count", "status": "pending",
            "rawInput": { "prompt": "p", "agent_type": "explore" } } }),
        json!({ "sessionId": "root", "update": {
            "sessionUpdate": "tool_call", "toolCallId": "second", "title": "Count", "status": "pending",
            "rawInput": { "prompt": "p", "agent_type": "explore" } } }),
        json!({ "sessionId": "root", "update": {
            "sessionUpdate": "tool_call_update", "toolCallId": "second", "status": "completed",
            "rawOutput": { "content": "Agent started in background with agent_id: 7454-abc." } } }),
        json!({ "sessionId": "root", "update": {
            "sessionUpdate": "tool_call", "toolCallId": "ls", "title": "ls", "status": "pending",
            "_meta": { "github.com/copilot": { "agentId": "7454-abc" } } } }),
    ];
    let out = replay(ProviderId::Copilot, &frames);
    let ls = out.tools.iter().find(|t| t.call_id == "ls");
    assert_eq!(ls.and_then(|t| t.parent_call_id.as_deref()), Some("second"));
    let second = out.tools.iter().find(|t| t.call_id == "second");
    assert_eq!(
        second
            .and_then(|t| t.subagent.clone())
            .and_then(|i| i.answer),
        None
    );
}
