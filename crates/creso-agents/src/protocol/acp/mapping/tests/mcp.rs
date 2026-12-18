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
