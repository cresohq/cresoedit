//! Payloads as Claude's ACP adapter sends them to a client with the AIR capability.

use serde_json::{Value, json};

use super::{AnnouncedTools, MAX_ANNOUNCED};
use crate::ApprovalMode;
use crate::protocol::acp::mapping::map_permission_request;

fn announced(id: &str, tool: &str) -> Value {
    json!({
        "sessionUpdate": "tool_call",
        "toolCallId": id,
        "title": format!("cresoedit: {tool}"),
        "status": "pending",
        "_meta": {
            "claudeCode": { "toolName": format!("mcp__cresoedit__{tool}") },
            "jetbrains": { "air": { "version": 1, "mcp": { "server": "cresoedit", "tool": tool } } },
            "is_mcp_tool_call": true
        }
    })
}

fn permission(id: &str, tool: &str, server: Option<&str>) -> Value {
    let meta = server.map_or_else(
        || json!({}),
        |server| json!({ "claudeCode": { "mcpServer": { "name": server, "source": "dynamic" } } }),
    );
    json!({
        "toolCall": {
            "toolCallId": id,
            "title": format!("cresoedit: {tool}"),
            "rawInput": {},
            "_meta": meta
        },
        "options": [
            { "optionId": "allow-once", "name": "Yes", "kind": "allow_once" },
            { "optionId": "reject", "name": "No", "kind": "reject_once" }
        ]
    })
}

/// Whether CresoEdit would approve the request without asking, in Ask mode.
fn auto_approved(tools: &AnnouncedTools, params: &Value) -> bool {
    let completed = tools.complete_permission(params);
    let request = map_permission_request(String::from("1"), completed.as_ref().unwrap_or(params));
    request.can_auto_approve_with_builtin_mcp(ApprovalMode::Ask, None, true)
}

#[test]
fn parallel_read_only_calls_are_approved_without_asking() {
    let mut tools = AnnouncedTools::default();
    tools.observe(&announced("toolu_a", "list_active_agents"));
    tools.observe(&announced("toolu_b", "get_editor_state"));
    // Without the announcement the request alone is not recognised (the bug).
    assert!(!auto_approved(
        &AnnouncedTools::default(),
        &permission("toolu_a", "list_active_agents", Some("cresoedit"))
    ));
    assert!(auto_approved(
        &tools,
        &permission("toolu_a", "list_active_agents", Some("cresoedit"))
    ));
    assert!(auto_approved(
        &tools,
        &permission("toolu_b", "get_editor_state", Some("cresoedit"))
    ));
}

#[test]
fn the_air_mcp_block_alone_names_the_tool() {
    let mut tools = AnnouncedTools::default();
    tools.observe(&json!({
        "sessionUpdate": "tool_call",
        "toolCallId": "toolu_c",
        "_meta": { "jetbrains": { "air": { "mcp": { "server": "cresoedit", "tool": "get_diagnostics" } } } }
    }));
    assert!(auto_approved(
        &tools,
        &permission("toolu_c", "get_diagnostics", Some("cresoedit"))
    ));
}

#[test]
fn mismatched_unknown_or_unstructured_requests_still_ask() {
    let mut tools = AnnouncedTools::default();
    tools.observe(&announced("toolu_a", "list_active_agents"));
    for params in [
        // Another server claims the call.
        permission("toolu_a", "list_active_agents", Some("evil")),
        // No structured server in the request.
        permission("toolu_a", "list_active_agents", None),
        // A call that was never announced.
        permission("toolu_x", "list_active_agents", Some("cresoedit")),
    ] {
        assert!(tools.complete_permission(&params).is_none(), "{params}");
        assert!(!auto_approved(&tools, &params), "{params}");
    }
    // An announced name that is not an MCP tool is not remembered.
    tools.observe(&json!({
        "toolCallId": "toolu_bash",
        "_meta": { "claudeCode": { "toolName": "Bash" } }
    }));
    assert!(
        tools
            .complete_permission(&permission("toolu_bash", "Bash", Some("cresoedit")))
            .is_none()
    );
}

#[test]
fn completed_requests_decide_like_requests_that_name_their_tool() {
    let mut tools = AnnouncedTools::default();
    for tool in ["get_settings", "delegate_task", "propose_changes"] {
        let id = format!("toolu_{tool}");
        tools.observe(&announced(&id, tool));
        let params = permission(&id, tool, Some("cresoedit"));
        let named = map_permission_request(
            String::from("1"),
            &json!({ "toolCall": { "_meta": { "claudeCode": { "toolName": format!("mcp__cresoedit__{tool}") } } } }),
        );
        assert_eq!(
            auto_approved(&tools, &params),
            named.can_auto_approve_with_builtin_mcp(ApprovalMode::Ask, None, true),
            "{tool}"
        );
    }
    // A proposal always waits for the user.
    assert!(!auto_approved(
        &tools,
        &permission(
            "toolu_propose_changes",
            "propose_changes",
            Some("cresoedit")
        )
    ));
}

#[test]
fn a_request_that_names_its_tool_is_left_alone() {
    let mut tools = AnnouncedTools::default();
    tools.observe(&announced("toolu_a", "list_active_agents"));
    let mut params = permission("toolu_a", "list_active_agents", Some("cresoedit"));
    if let Some(meta) = params.pointer_mut("/toolCall/_meta/claudeCode")
        && let Some(object) = meta.as_object_mut()
    {
        object.insert(String::from("toolName"), json!("mcp__cresoedit__get_doc"));
    }
    assert!(tools.complete_permission(&params).is_none());
}

#[test]
fn finished_and_old_calls_are_forgotten() {
    let mut tools = AnnouncedTools::default();
    tools.observe(&announced("toolu_a", "list_active_agents"));
    tools.observe(&json!({ "sessionUpdate": "tool_call_update", "toolCallId": "toolu_a", "status": "completed" }));
    assert!(tools.names.is_empty() && tools.order.is_empty());

    for n in 0..MAX_ANNOUNCED + 10 {
        tools.observe(&announced(&format!("toolu_{n}"), "get_doc"));
    }
    assert_eq!(tools.names.len(), MAX_ANNOUNCED);
    assert_eq!(tools.order.len(), MAX_ANNOUNCED);
    assert!(!tools.names.contains_key("toolu_0"));
    assert!(
        tools
            .names
            .contains_key(&format!("toolu_{}", MAX_ANNOUNCED + 9))
    );
}
