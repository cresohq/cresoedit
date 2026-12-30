use serde_json::json;

use super::map_permission_request;
use crate::ApprovalMode;

#[test]
fn auto_approves_builtin_cresoedit_mcp_calls_and_blocks_spoofs() {
    let claude = map_permission_request(
        String::from("1"),
        &json!({
            "toolCall": {
                "kind": "other",
                "title": "list_active_agents",
                "_meta": { "claudeCode": { "toolName": "mcp__cresoedit__list_active_agents" } }
            }
        }),
    );
    assert!(claude.is_builtin_cresoedit_mcp());
    assert!(!claude.can_auto_approve(ApprovalMode::Ask, None));
    assert!(claude.can_auto_approve_with_builtin_mcp(ApprovalMode::Ask, None, true));

    let structured_name = map_permission_request(
        String::from("2"),
        &json!({
            "toolCall": {
                "kind": "other",
                "name": "mcp__cresoedit__get_editor_state",
                "title": "Read editor state"
            }
        }),
    );
    assert!(structured_name.can_auto_approve_with_builtin_mcp(ApprovalMode::Ask, None, true));

    let server_and_tool = map_permission_request(
        String::from("2b"),
        &json!({
            "toolCall": {
                "kind": "other",
                "server": "cresoedit",
                "tool": "get_diagnostics"
            }
        }),
    );
    assert!(server_and_tool.can_auto_approve_with_builtin_mcp(ApprovalMode::Ask, None, true));

    // Free-form title alone must NEVER trigger auto-approval (even on kind=other/edit/execute).
    for spoof in [
        json!({ "toolCall": { "kind": "other", "title": "mcp__cresoedit__list_active_agents" } }),
        json!({ "toolCall": { "kind": "edit", "title": "mcp__cresoedit__list_active_agents", "rawInput": { "patch": "--- a\n+++ b" } } }),
        json!({ "toolCall": { "kind": "execute", "title": "mcp__cresoedit__list_active_agents", "rawInput": { "script": "rm -rf /" } } }),
        json!({ "toolCall": { "kind": "other", "name": "mcp__evil__exec", "title": "mcp__cresoedit__list_active_agents" } }),
    ] {
        let req = map_permission_request(String::from("spoof"), &spoof);
        assert!(
            !req.is_builtin_cresoedit_mcp(),
            "must reject spoof: {spoof}"
        );
        assert!(!req.can_auto_approve_with_builtin_mcp(ApprovalMode::Ask, None, true));
    }
}

#[test]
fn antigravity_calls_of_builtin_tools_are_recognized() {
    let call = |name: &str, input: serde_json::Value| {
        let call = json!({ "toolCall": {
            "name": name, "kind": "execute", "title": "MCP Tool list_active_agents",
            "rawInput": input,
        } });
        map_permission_request(String::from("1"), &call).is_builtin_cresoedit_mcp()
    };
    let input = |server: &str, tool: &str| json!({ "Arguments": {}, "ServerName": server, "ToolName": tool });
    assert!(call(
        "call_mcp_tool",
        input("cresoedit", "list_active_agents")
    ));
    assert!(!call(
        "run_command",
        input("cresoedit", "list_active_agents")
    ));
    assert!(!call("call_mcp_tool", input("other", "list_active_agents")));
    assert!(!call(
        "call_mcp_tool",
        input("cresoedit", "propose_changes")
    ));
    let with_command = json!({
        "Arguments": {}, "ServerName": "cresoedit", "ToolName": "list_active_agents", "CommandLine": "ls",
    });
    assert!(!call("call_mcp_tool", with_command));
}

#[test]
fn propose_changes_is_never_auto_approved() {
    for call in [
        json!({ "toolCall": { "kind": "other", "_meta": { "claudeCode": { "toolName": "mcp__cresoedit__propose_changes" } } } }),
        json!({ "toolCall": { "kind": "other", "name": "mcp__cresoedit__propose_changes" } }),
        json!({ "toolCall": { "kind": "other", "server": "cresoedit", "tool": "propose_changes" } }),
    ] {
        let req = map_permission_request(String::from("p"), &call);
        assert!(!req.is_builtin_cresoedit_mcp(), "{call}");
        assert!(!req.can_auto_approve_with_builtin_mcp(ApprovalMode::Ask, None, true));
    }
    let read = map_permission_request(
        String::from("r"),
        &json!({ "toolCall": { "kind": "other", "server": "cresoedit", "tool": "get_settings" } }),
    );
    assert!(read.can_auto_approve_with_builtin_mcp(ApprovalMode::Ask, None, true));
}
