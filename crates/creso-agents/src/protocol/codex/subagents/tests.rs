use serde_json::{Value, json};

use super::*;
use crate::{SubagentStatus, ToolCallEntry, group_tool_calls, subagent_status};

struct Replay {
    tools: Vec<ToolCallInfo>,
    text: String,
    turn_ends: usize,
}

fn frames() -> Vec<Value> {
    serde_json::from_str(include_str!("../../fixtures/codex/subagent.json")).unwrap_or_default()
}

/// Mirrors the notification branch of the Codex event loop.
fn replay(frames: &[Value]) -> Replay {
    let mut router = CodexSubagents::default();
    let mut out = Replay {
        tools: Vec::new(),
        text: String::new(),
        turn_ends: 0,
    };
    for frame in frames {
        let method = frame
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let params = frame.get("params").cloned().unwrap_or(Value::Null);
        let events: Vec<AgentEvent> = match router.route(method, &params, "main-thread") {
            CodexRoute::Drop => continue,
            CodexRoute::Tools(tools) => tools
                .into_iter()
                .map(|tool_call| AgentEvent::ToolCallUpdated {
                    local_id: 1,
                    tool_call,
                })
                .collect(),
            CodexRoute::Main => map_notification(1, method, &params).into_iter().collect(),
        };
        for event in events {
            match event {
                AgentEvent::ToolCallUpdated { tool_call, .. } => {
                    match out
                        .tools
                        .iter_mut()
                        .find(|t| t.call_id == tool_call.call_id)
                    {
                        Some(known) => known.merge_update(tool_call),
                        None => out.tools.push(tool_call),
                    }
                }
                AgentEvent::TextDelta { delta, .. } => out.text += &delta,
                AgentEvent::TurnCompleted { .. } => out.turn_ends += 1,
                _ => {}
            }
        }
    }
    out
}

#[test]
fn child_thread_fills_the_block_and_does_not_end_the_turn() -> Result<(), String> {
    let out = replay(&frames());
    assert_eq!(
        out.turn_ends, 1,
        "only the main thread's turn ends the turn"
    );
    assert_eq!(out.text, "3", "the subagent's text stays out of the reply");

    let entries = group_tool_calls(&out.tools);
    let mut blocks = entries.iter().filter_map(|entry| match entry {
        ToolCallEntry::Subagent {
            launch, children, ..
        } => Some((launch, children)),
        ToolCallEntry::Call { .. } => None,
    });
    let (launch, children) = blocks
        .next()
        .ok_or_else(|| format!("no subagent block in {:#?}", out.tools))?;
    assert!(blocks.next().is_none());
    assert_eq!(launch.call_id, "call_spawn");
    let ids: Vec<&str> = children.iter().map(|(_, c)| c.call_id.as_str()).collect();
    assert_eq!(ids, ["exec-child"]);
    assert_eq!(subagent_status(launch, children), SubagentStatus::Completed);
    let info = launch.subagent.clone().unwrap_or_default();
    assert_eq!(info.label, "count_files");
    assert_eq!(info.answer.as_deref(), Some("3"));
    assert_eq!(info.state, Some(SubagentState::Completed));

    let wait = out.tools.iter().find(|t| t.call_id == "call_wait");
    assert_eq!(wait.map(|t| t.summary.as_str()), Some("Wait for subagents"));
    assert!(out.tools.iter().all(|t| t.name != "subAgentActivity"));
    Ok(())
}

#[test]
fn unknown_threads_are_dropped() {
    let mut router = CodexSubagents::default();
    let params = json!({ "threadId": "other", "turn": { "status": "completed" } });
    assert_eq!(
        router.route("turn/completed", &params, "main-thread"),
        CodexRoute::Drop
    );
    let main = json!({ "threadId": "main-thread", "turn": { "status": "completed" } });
    assert_eq!(
        router.route("turn/completed", &main, "main-thread"),
        CodexRoute::Main
    );
}

#[test]
fn spawn_agent_call_links_its_receivers() -> Result<(), String> {
    let mut router = CodexSubagents::default();
    let spawn = json!({ "threadId": "main-thread", "item": {
        "type": "collabAgentToolCall", "id": "spawn-1", "tool": "spawnAgent",
        "status": "completed", "receiverThreadIds": ["kid"], "prompt": "Count files" } });
    let CodexRoute::Tools(tools) = router.route("item/completed", &spawn, "main-thread") else {
        return Err(String::from("spawn not handled"));
    };
    let prompt = tools
        .first()
        .and_then(|t| t.subagent.as_ref())
        .and_then(|s| s.prompt.clone());
    assert_eq!(prompt.as_deref(), Some("Count files"));

    // The activity of the same thread updates the existing launch instead of a second one.
    let started = json!({ "threadId": "main-thread", "item": {
        "type": "subAgentActivity", "id": "act-1", "kind": "started",
        "agentThreadId": "kid", "agentPath": "/root/counter" } });
    let CodexRoute::Tools(tools) = router.route("item/started", &started, "main-thread") else {
        return Err(String::from("activity not handled"));
    };
    assert_eq!(tools.first().map(|t| t.call_id.as_str()), Some("spawn-1"));

    let child = json!({ "threadId": "kid", "item": {
        "type": "commandExecution", "id": "exec", "command": "ls", "status": "inProgress" } });
    let CodexRoute::Tools(tools) = router.route("item/started", &child, "main-thread") else {
        return Err(String::from("child item not handled"));
    };
    assert_eq!(
        tools.first().and_then(|t| t.parent_call_id.as_deref()),
        Some("spawn-1")
    );
    Ok(())
}
