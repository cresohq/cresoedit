use serde_json::json;

use super::super::parse_acp_tool_call;
use crate::ToolCallStatus;

#[test]
fn recognizes_claude_mcp_tool_call_with_arguments() -> Result<(), &'static str> {
    let started = parse_acp_tool_call(&json!({
        "sessionUpdate": "tool_call",
        "toolCallId": "toolu_1",
        "title": "mcp__github__list_issues",
        "kind": "other",
        "status": "pending",
        "rawInput": { "repo": "cresohq/cresoedit", "state": "open" },
        "_meta": { "claudeCode": { "toolName": "mcp__github__list_issues" } }
    }));
    let mcp = started.mcp.clone().ok_or("missing MCP call")?;
    assert_eq!(
        (mcp.server.as_str(), mcp.tool.as_str()),
        ("github", "list_issues")
    );
    assert_eq!(
        mcp.arguments.as_deref(),
        Some(r#"{"repo":"cresohq/cresoedit","state":"open"}"#)
    );

    let mut call = started;
    call.merge_update(parse_acp_tool_call(&json!({
        "sessionUpdate": "tool_call_update",
        "toolCallId": "toolu_1",
        "status": "completed",
        "rawOutput": [{ "type": "text", "text": "#444 Show MCP tool calls" }]
    })));
    assert_eq!(call.status, ToolCallStatus::Completed);
    assert_eq!(call.output.as_deref(), Some("#444 Show MCP tool calls"));
    assert!(
        call.mcp
            .is_some_and(|mcp| mcp.tool == "list_issues" && mcp.arguments.is_some()),
        "a later update without a title keeps the MCP call"
    );
    Ok(())
}

#[test]
fn recognizes_mcp_tool_from_meta_name_only() -> Result<(), &'static str> {
    let call = parse_acp_tool_call(&json!({
        "sessionUpdate": "tool_call",
        "toolCallId": "toolu_2",
        "title": "List issues",
        "_meta": { "claudeCode": { "toolName": "mcp__linear__list_issues" } }
    }));
    let mcp = call.mcp.ok_or("missing MCP call")?;
    assert_eq!(mcp.server, "linear");
    assert_eq!(mcp.arguments, None);
    Ok(())
}

#[test]
fn recognizes_gemini_mcp_title_and_failed_result() {
    let call = parse_acp_tool_call(&json!({
        "sessionUpdate": "tool_call",
        "toolCallId": "call_3",
        "title": "get_issue (github MCP Server)",
        "status": "failed",
        "rawOutput": "MCP error -32602: issue not found"
    }));
    assert_eq!(call.status, ToolCallStatus::Failed);
    assert_eq!(
        call.output.as_deref(),
        Some("MCP error -32602: issue not found")
    );
    assert_eq!(call.mcp.map(|mcp| mcp.tool).as_deref(), Some("get_issue"));
}

#[test]
fn builtin_tools_have_no_mcp_call() {
    let call = parse_acp_tool_call(&json!({
        "sessionUpdate": "tool_call",
        "toolCallId": "toolu_4",
        "title": "Read",
        "kind": "read",
        "rawInput": { "file_path": "/tmp/a.rs" }
    }));
    assert_eq!(call.mcp, None);
}

#[test]
fn claude_adapter_builtin_tools_are_not_mcp_calls() {
    let call = parse_acp_tool_call(&json!({
        "sessionUpdate": "tool_call",
        "toolCallId": "toolu_5",
        "title": "Read src/main.rs",
        "kind": "read",
        "rawInput": { "file_path": "/tmp/src/main.rs" },
        "_meta": { "claudeCode": { "toolName": "mcp__acp__Read" } }
    }));
    assert_eq!(call.mcp, None);
}

/// The updates Claude's adapter sends for an MCP call: the name first, then the arguments and
/// the result in updates that do not repeat it.
#[test]
fn claude_adapter_updates_without_the_name_complete_the_mcp_call() -> Result<(), &'static str> {
    let mut call = parse_acp_tool_call(&json!({
        "sessionUpdate": "tool_call",
        "toolCallId": "toolu_6",
        "name": "mcp__everything__echo",
        "title": "everything: echo",
        "kind": "other",
        "status": "pending",
        "content": [],
        "_meta": { "claudeCode": { "toolName": "mcp__everything__echo" } }
    }))
    .into_new_call();
    call.merge_update(parse_acp_tool_call(&json!({
        "sessionUpdate": "tool_call_update",
        "toolCallId": "toolu_6",
        "rawInput": { "message": "probe42" }
    })));
    call.merge_update(parse_acp_tool_call(&json!({
        "sessionUpdate": "tool_call_update",
        "toolCallId": "toolu_6",
        "status": "completed",
        "content": [{ "type": "content", "content": { "type": "text", "text": "Echo: probe42" } }]
    })));
    let mcp = call.mcp.as_ref().ok_or("missing MCP call")?;
    assert_eq!(
        (mcp.server.as_str(), mcp.tool.as_str()),
        ("everything", "echo")
    );
    assert_eq!(mcp.arguments.as_deref(), Some(r#"{"message":"probe42"}"#));
    assert_eq!(mcp.result, None);
    assert_eq!(call.status, ToolCallStatus::Completed);
    assert_eq!(call.output.as_deref(), Some("Echo: probe42"));
    Ok(())
}

#[test]
fn updates_without_the_name_leave_builtin_tools_alone() {
    let mut call = parse_acp_tool_call(&json!({
        "sessionUpdate": "tool_call",
        "toolCallId": "toolu_7",
        "title": "Read src/main.rs",
        "kind": "read",
        "_meta": { "claudeCode": { "toolName": "Read" } }
    }))
    .into_new_call();
    call.merge_update(parse_acp_tool_call(&json!({
        "sessionUpdate": "tool_call_update",
        "toolCallId": "toolu_7",
        "rawInput": { "file_path": "/tmp/src/main.rs" },
        "status": "completed",
        "content": [{ "type": "content", "content": { "type": "text", "text": "fn main() {}" } }]
    })));
    assert_eq!(call.mcp, None);
    assert_eq!(
        call.output, None,
        "built-in tools keep their output as before"
    );
}

#[test]
fn an_unknown_call_is_not_an_mcp_call_without_its_name() {
    let call = parse_acp_tool_call(&json!({
        "sessionUpdate": "tool_call_update",
        "toolCallId": "toolu_8",
        "rawInput": { "message": "hi" }
    }))
    .into_new_call();
    assert_eq!(call.mcp, None);
}

#[test]
fn long_results_are_cut() {
    let long = "x".repeat(5000);
    let mut call = parse_acp_tool_call(&json!({
        "sessionUpdate": "tool_call",
        "toolCallId": "toolu_9",
        "_meta": { "claudeCode": { "toolName": "mcp__fs__read" } }
    }))
    .into_new_call();
    call.merge_update(parse_acp_tool_call(&json!({
        "sessionUpdate": "tool_call_update",
        "toolCallId": "toolu_9",
        "content": [
            { "type": "content", "content": { "type": "text", "text": long } },
            { "type": "content", "content": { "type": "text", "text": "more" } }
        ]
    })));
    let output = call.output.unwrap_or_default();
    assert!(output.ends_with('…'));
    assert!(output.chars().count() <= 601);
}

#[test]
fn fenced_errors_show_without_the_fence() {
    let mut call = parse_acp_tool_call(&json!({
        "sessionUpdate": "tool_call",
        "toolCallId": "toolu_10",
        "_meta": { "claudeCode": { "toolName": "mcp__everything__get-sum" } }
    }))
    .into_new_call();
    call.merge_update(parse_acp_tool_call(&json!({
        "sessionUpdate": "tool_call_update",
        "toolCallId": "toolu_10",
        "status": "failed",
        "content": [{ "type": "content", "content": {
            "type": "text",
            "text": "```\nMCP error -32602: Invalid input\n```"
        } }]
    })));
    assert_eq!(call.status, ToolCallStatus::Failed);
    assert_eq!(
        call.output.as_deref(),
        Some("MCP error -32602: Invalid input")
    );
}

#[test]
fn content_without_the_name_keeps_an_output_from_raw_output() {
    let mut call = parse_acp_tool_call(&json!({
        "sessionUpdate": "tool_call",
        "toolCallId": "toolu_8",
        "name": "mcp__everything__echo",
        "status": "pending",
        "_meta": { "claudeCode": { "toolName": "mcp__everything__echo" } }
    }))
    .into_new_call();
    call.merge_update(parse_acp_tool_call(&json!({
        "sessionUpdate": "tool_call_update",
        "toolCallId": "toolu_8",
        "rawOutput": "full result"
    })));
    call.merge_update(parse_acp_tool_call(&json!({
        "sessionUpdate": "tool_call_update",
        "toolCallId": "toolu_8",
        "status": "completed",
        "content": [{ "type": "content", "content": { "type": "text", "text": "done" } }]
    })));
    assert!(call.mcp.is_some());
    assert_eq!(call.output.as_deref(), Some("full result"));
}
