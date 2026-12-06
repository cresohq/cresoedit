use serde_json::json;

use super::*;
use crate::{PlanDecision, PlanTodoStatus};

#[test]
fn maps_documented_tool_call() -> Result<(), Box<dyn std::error::Error>> {
    // https://agentclientprotocol.com/protocol/v1/tool-calls#creating
    let frame: Value = serde_json::from_str(include_str!("../../fixtures/acp/tool-call.json"))?;
    assert_eq!(
        frame.get("method").and_then(Value::as_str),
        Some("session/update")
    );
    let params = frame.get("params").ok_or("missing notification params")?;
    let Some(AgentEvent::ToolCallUpdated {
        local_id,
        tool_call,
    }) = map_session_update(7, "sess_abc123def456", params)
    else {
        return Err("expected a tool call event".into());
    };
    assert_eq!(local_id, 7);
    assert_eq!(tool_call.call_id, "call_001");
    assert_eq!(tool_call.name, "Read");
    assert_eq!(tool_call.summary, "Reading configuration file");
    assert_eq!(tool_call.status, ToolCallStatus::Pending);
    Ok(())
}

#[test]
fn maps_documented_permission_options() -> Result<(), Box<dyn std::error::Error>> {
    // https://agentclientprotocol.com/protocol/v1/tool-calls#requesting-permission
    let frame: Value =
        serde_json::from_str(include_str!("../../fixtures/acp/request-permission.json"))?;
    let request_id = frame.get("id").ok_or("missing request id")?.to_string();
    let params = frame.get("params").ok_or("missing request params")?;
    let request = map_permission_request(request_id, params);
    assert_eq!(request.request_id, "5");
    assert_eq!(request.title, "Agent requests permission");
    assert_eq!(
        request
            .options
            .iter()
            .map(|option| (option.option_id.as_str(), option.kind))
            .collect::<Vec<_>>(),
        [
            ("allow-once", PermissionOptionKind::AllowOnce),
            ("reject-once", PermissionOptionKind::RejectOnce)
        ]
    );
    Ok(())
}

#[test]
fn maps_titles_only_for_the_matching_session() {
    let params = json!({
        "sessionId": "chat-1",
        "update": { "sessionUpdate": "session_info_update", "title": " Fix parser " }
    });
    assert!(map_session_update(7, "chat-2", &params).is_none());
    assert!(matches!(
        map_session_update(7, "chat-1", &params),
        Some(AgentEvent::TitleUpdated { local_id: 7, remote_session_id, title })
            if remote_session_id == "chat-1" && title == "Fix parser"
    ));

    let long = "t".repeat(crate::MAX_CHAT_TITLE_CHARS + 20);
    let long_params = json!({
        "sessionId": "chat-1",
        "update": { "sessionUpdate": "session_info_update", "title": long }
    });
    assert!(matches!(
        map_session_update(7, "chat-1", &long_params),
        Some(AgentEvent::TitleUpdated { title, .. })
            if title.chars().count() == crate::MAX_CHAT_TITLE_CHARS
                && title == "t".repeat(crate::MAX_CHAT_TITLE_CHARS)
    ));
}

#[test]
fn parses_cursor_create_plan_payload() {
    let params = json!({
        "toolCallId": "call_124",
        "name": "Refactor tabs",
        "overview": "Tighten layout behavior.",
        "plan": "1. Inspect\n2. Update",
        "todos": [
            { "id": "todo-1", "content": "Inspect", "status": "completed" },
            { "id": "todo-2", "content": "Update", "status": "pending" }
        ],
        "isProject": false
    });
    let plan = parse_cursor_create_plan(String::from("42"), &params);
    assert_eq!(plan.request_id, "42");
    assert_eq!(plan.tool_call_id, "call_124");
    assert_eq!(plan.name.as_deref(), Some("Refactor tabs"));
    assert_eq!(plan.todos.len(), 2);
    assert_eq!(
        plan.todos.first().map(|t| t.status),
        Some(PlanTodoStatus::Completed)
    );
    assert_eq!(plan.decision, PlanDecision::Pending);
    assert_ne!(plan.plan_markdown, "");
}

#[test]
fn create_plan_result_uses_nested_outcome_envelope() {
    assert_eq!(
        cursor_create_plan_result(true, None),
        json!({ "outcome": { "outcome": "accepted" } })
    );
    assert_eq!(
        cursor_create_plan_result(false, None),
        json!({ "outcome": { "outcome": "rejected" } })
    );
    assert_eq!(
        cursor_create_plan_result(false, Some(String::from("not that"))),
        json!({ "outcome": { "outcome": "rejected", "reason": "not that" } })
    );
}

#[test]
fn extracts_acp_diff_content_paths_as_edits() {
    let update = json!({
        "sessionUpdate": "tool_call_update",
        "toolCallId": "call_diff_1",
        "status": "completed",
        "content": [
            {
                "type": "diff",
                "path": "/project/src/app.rs",
                "oldText": "fn a() {}",
                "newText": "fn b() {}"
            }
        ]
    });
    let call = parse_acp_tool_call(&update);
    assert_eq!(call.name, "Edit");
    assert!(call.is_file_edit());
    assert_eq!(
        call.touched_files,
        vec![PathBuf::from("/project/src/app.rs")]
    );
}

#[test]
fn maps_available_commands_update() -> Result<(), Box<dyn std::error::Error>> {
    let frame: Value = serde_json::from_str(include_str!(
        "../../fixtures/acp/available-commands-update.json"
    ))?;
    let params = frame.get("params").ok_or("missing notification params")?;
    let Some(AgentEvent::CommandsUpdated { local_id, commands }) =
        map_session_update(7, "sess_abc123def456", params)
    else {
        return Err("expected CommandsUpdated".into());
    };
    assert_eq!(local_id, 7);
    let names: Vec<_> = commands.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["web", "test"]);
    Ok(())
}

#[test]
fn raw_output_content_blocks_show_their_text() {
    let blocks = json!([{ "type": "text", "text": "line one" }, { "type": "text", "text": "two" }]);
    assert_eq!(raw_output_preview(&blocks), "line one\ntwo");
    assert_eq!(raw_output_preview(&json!("plain")), "plain");
    assert_eq!(raw_output_preview(&json!({ "exit": 0 })), r#"{"exit":0}"#);
}
