use std::sync::Arc;

use super::{
    LAUNCH_PREFIX, claim_parent_call, finish_launch, launch_info, mirror_call,
    settle_interrupted_runs, synthetic_launch,
};
use crate::creso_mcp::delegation::{DelegationOutcome, DelegationStatus};
use crate::delegation::book::outcome;
use crate::delegation::book::tests::{message, target};
use crate::{
    ChatMessage, ChatMessageRole, McpCall, SubagentState, SubagentStatus, ToolCallEntry,
    ToolCallInfo, ToolCallStatus, group_tool_calls, place_in_launch_message, subagent_status,
};

fn delegate_call(id: &str, arguments: &str, status: ToolCallStatus) -> ToolCallInfo {
    ToolCallInfo {
        call_id: id.to_owned(),
        name: String::from("mcp__cresoedit__delegate_task"),
        status,
        mcp: Some(McpCall {
            server: String::from("cresoedit"),
            tool: String::from("delegate_task"),
            arguments: Some(arguments.to_owned()),
            result: None,
        }),
        ..ToolCallInfo::default()
    }
}

#[test]
fn the_delegating_call_becomes_the_block() {
    let info = launch_info("Codex · gpt-5", "Review", "Review the parser changes");
    let mut messages = vec![message(
        1,
        ChatMessageRole::Assistant,
        "",
        vec![
            delegate_call("a", r#"{"task":"Something else"}"#, ToolCallStatus::Running),
            delegate_call(
                "b",
                r#"{"task":"Review the parser changes"}"#,
                ToolCallStatus::Running,
            ),
            delegate_call("c", r#"{"task":"Done before"}"#, ToolCallStatus::Completed),
        ],
    )];
    assert_eq!(
        claim_parent_call(&mut messages, &info, "Review the parser changes").as_deref(),
        Some("b")
    );
    // The next run takes the newest unclaimed running call.
    let other = launch_info("Cursor", "Other", "Unrelated task");
    assert_eq!(
        claim_parent_call(&mut messages, &other, "Unrelated task").as_deref(),
        Some("a")
    );
    assert_eq!(claim_parent_call(&mut messages, &other, "x"), None);
    let claimed = messages
        .first()
        .and_then(|m| m.tool_calls.get(1))
        .and_then(|call| call.subagent.clone());
    assert_eq!(
        claimed.and_then(|info| info.agent),
        Some(String::from("Codex · gpt-5"))
    );
}

#[test]
fn subagent_calls_nest_into_the_block() -> Result<(), String> {
    let info = launch_info("Codex · gpt-5", "Review", "Review");
    let launch = synthetic_launch(7, info);
    assert_eq!(launch.call_id, format!("{LAUNCH_PREFIX}7"));
    let mut messages = vec![message(
        1,
        ChatMessageRole::Assistant,
        "",
        vec![launch.clone()],
    )];

    let child_call = ToolCallInfo {
        call_id: String::from("t1"),
        name: String::from("read"),
        status: ToolCallStatus::Running,
        ..ToolCallInfo::default()
    };
    let mirrored = mirror_call(&child_call, &launch.call_id);
    assert_eq!(mirrored.call_id, format!("{}/t1", launch.call_id));
    assert_eq!(
        mirrored.parent_call_id.as_deref(),
        Some(launch.call_id.as_str())
    );
    assert!(place_in_launch_message(&mut messages, mirrored).is_none());
    // A later update of the same call merges instead of adding a row.
    let done = ToolCallInfo {
        status: ToolCallStatus::Completed,
        ..child_call
    };
    assert!(place_in_launch_message(&mut messages, mirror_call(&done, &launch.call_id)).is_none());

    let calls = messages
        .first()
        .map_or_else(Vec::new, |m| m.tool_calls.clone());
    let entries = group_tool_calls(&calls);
    assert_eq!(entries.len(), 1);
    let Some(ToolCallEntry::Subagent {
        launch, children, ..
    }) = entries.first()
    else {
        return Err(String::from("expected a subagent block"));
    };
    assert_eq!(children.len(), 1);
    assert_eq!(
        children.first().map(|(_, call)| call.status),
        Some(ToolCallStatus::Completed)
    );
    assert_eq!(subagent_status(launch, children), SubagentStatus::Running);
    Ok(())
}

#[test]
fn nested_parent_ids_keep_their_prefix() {
    let inner = ToolCallInfo {
        call_id: String::from("t2"),
        parent_call_id: Some(String::from("t1")),
        ..ToolCallInfo::default()
    };
    assert_eq!(
        mirror_call(&inner, "L").parent_call_id.as_deref(),
        Some("L/t1")
    );
}

#[test]
fn follow_up_keeps_the_first_answer_and_reopens_the_same_card() {
    let launch = synthetic_launch(42, launch_info("Codex", "Check", "Task"));
    let id = launch.call_id.clone();
    let mut messages = vec![message(1, ChatMessageRole::Assistant, "", vec![launch])];
    let answer = |text: &str| {
        outcome(
            &target(),
            DelegationStatus::Completed,
            (Some(text.to_owned()), Vec::new()),
            None,
        )
    };
    finish_launch(&mut messages, &id, &answer("First"));
    super::resume_launch(&mut messages, &id, "Why?");
    let info = |ms: &[Arc<ChatMessage>]| {
        ms.first()
            .and_then(|m| m.tool_calls.first())
            .and_then(|c| c.subagent.clone())
    };
    assert_eq!(
        info(&messages).and_then(|i| i.state),
        Some(SubagentState::Running)
    );
    finish_launch(&mut messages, &id, &answer("Second"));
    assert_eq!(
        info(&messages).and_then(|i| i.answer).as_deref(),
        Some("First\n\nFollow-up\nWhy?\n\nSecond")
    );
}

#[test]
fn finished_runs_update_their_block() {
    let cases = [
        (
            DelegationStatus::Completed,
            SubagentState::Completed,
            ToolCallStatus::Completed,
        ),
        (
            DelegationStatus::Failed,
            SubagentState::Failed,
            ToolCallStatus::Failed,
        ),
        (
            DelegationStatus::TimedOut,
            SubagentState::Failed,
            ToolCallStatus::Failed,
        ),
        (
            DelegationStatus::Cancelled,
            SubagentState::Stopped,
            ToolCallStatus::Failed,
        ),
    ];
    for (status, state, call_status) in cases {
        let launch = synthetic_launch(1, launch_info("Cursor", "T", "Task"));
        let id = launch.call_id.clone();
        let running_child = mirror_call(
            &ToolCallInfo {
                call_id: String::from("x"),
                status: ToolCallStatus::Running,
                ..ToolCallInfo::default()
            },
            &id,
        );
        let mut messages = vec![message(
            1,
            ChatMessageRole::Assistant,
            "",
            vec![launch, running_child],
        )];
        let result = outcome(
            &target(),
            status,
            (Some(String::from("answer")), Vec::new()),
            (status != DelegationStatus::Completed).then(|| String::from("why")),
        );
        finish_launch(&mut messages, &id, &result);
        let calls = messages
            .first()
            .map_or_else(Vec::new, |m| m.tool_calls.clone());
        let block = calls.first();
        assert_eq!(
            block
                .and_then(|c| c.subagent.as_ref())
                .and_then(|i| i.state),
            Some(state)
        );
        assert_eq!(block.map(|c| c.status), Some(call_status));
        assert_eq!(
            block
                .and_then(|c| c.subagent.as_ref())
                .and_then(|i| i.answer.as_deref()),
            Some("answer")
        );
        assert_eq!(calls.get(1).map(|c| c.status), Some(ToolCallStatus::Failed));
    }
}

#[test]
fn a_claimed_call_keeps_the_agents_own_status() {
    let mut messages = vec![message(
        1,
        ChatMessageRole::Assistant,
        "",
        vec![delegate_call("own", "{}", ToolCallStatus::Running)],
    )];
    let info = launch_info("Cursor", "T", "Task");
    let id = claim_parent_call(&mut messages, &info, "Task").unwrap_or_default();
    let failed = DelegationOutcome::rejected("limit");
    finish_launch(&mut messages, &id, &failed);
    let call = messages.first().and_then(|m| m.tool_calls.first()).cloned();
    assert_eq!(
        call.as_ref().map(|c| c.status),
        Some(ToolCallStatus::Running)
    );
    assert_eq!(
        call.and_then(|c| c.subagent).and_then(|i| i.answer),
        Some(String::from("limit"))
    );
}

#[test]
fn runs_saved_while_going_on_end_as_stopped() {
    let running = synthetic_launch(4, launch_info("Codex", "Review", "Check the diff"));
    let inner = ToolCallInfo {
        call_id: format!("{}/t1", running.call_id),
        status: ToolCallStatus::Running,
        ..ToolCallInfo::default()
    };
    let native = ToolCallInfo {
        call_id: String::from("task-1"),
        subagent: Some(crate::SubagentInfo {
            state: Some(SubagentState::Running),
            ..crate::SubagentInfo::default()
        }),
        ..ToolCallInfo::default()
    };
    let messages = vec![message(
        1,
        ChatMessageRole::Assistant,
        "",
        vec![running, inner, native],
    )];
    let settled = settle_interrupted_runs(messages);
    let calls = settled
        .first()
        .map_or_else(Vec::new, |m| m.tool_calls.clone());
    let states: Vec<_> = calls
        .iter()
        .map(|call| {
            (
                call.status,
                call.subagent.as_ref().and_then(|info| info.state),
            )
        })
        .collect();
    assert_eq!(
        states,
        vec![
            (ToolCallStatus::Failed, Some(SubagentState::Stopped)),
            (ToolCallStatus::Failed, None),
            // A provider's own subagent is not CresoEdit's to end.
            (ToolCallStatus::Pending, Some(SubagentState::Running)),
        ]
    );
}
