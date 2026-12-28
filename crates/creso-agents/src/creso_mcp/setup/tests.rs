use serde_json::json;

use std::path::Path;

use super::super::protocol::{ToolCallOutcome, handle_jsonrpc_line_for, tool_definitions_for};
use super::super::{
    PROPOSAL_WAIT_SECS, ToolAccess, build_launch_server, is_builtin_mcp_tool_name, is_builtin_tool,
    is_propose_tool_name,
};
use super::{
    ChangeOutcome, ChangeRequest, ChangeStatus, EditAction, ExtensionAction, MAX_CHANGES,
    outcomes_json, parse_changes, proposal_reason,
};

#[test]
fn parses_every_change_type() -> Result<(), String> {
    let parsed = parse_changes(&json!({ "changes": [
        { "type": "setting", "key": "theme_id", "value": "light" },
        { "type": "keybinding", "preset": "emacs" },
        { "type": "keybinding", "action": "quick_open", "keys": ["cmd-p"] },
        { "type": "keybinding", "action": "quick_open", "reset": true },
        { "type": "extension", "id": "creso.hex", "action": "install" },
        { "type": "extension", "id": "creso.hex", "action": "setting", "key": "rows", "value": 16 },
        { "type": "snippet", "action": "create", "language": "rust", "name": "test", "prefix": "tst", "body": "#[test]\nfn $1() {}" },
        { "type": "skill", "action": "create", "name": "review", "text": "Review this." },
        { "type": "agent_profile", "action": "create", "provider": "codex", "label": "Work" },
        { "type": "task", "action": "create", "name": "Test", "command": "cargo test" },
        { "type": "routine", "action": "create", "name": "Triage", "prompt": "Triage issues", "schedule": { "repeat": "daily", "time": "08:00" } },
        { "type": "pilot", "key": "max_parallel", "value": 2 },
    ]}))?;
    let parsed: Vec<ChangeRequest> = parsed.into_iter().collect::<Result<_, _>>()?;
    assert_eq!(parsed.len(), 12);
    let at = |index: usize| parsed.get(index).ok_or_else(|| format!("missing {index}"));
    assert!(matches!(at(1)?, ChangeRequest::KeymapPreset { preset } if preset == "emacs"));
    assert!(
        matches!(at(2)?, ChangeRequest::Keybinding { keys: Some(keys), .. } if keys == &["cmd-p"])
    );
    assert!(matches!(
        at(3)?,
        ChangeRequest::Keybinding { keys: None, .. }
    ));
    assert!(matches!(
        at(4)?,
        ChangeRequest::Extension {
            action: ExtensionAction::Install,
            ..
        }
    ));
    assert!(matches!(
        at(5)?,
        ChangeRequest::ExtensionSetting { value: Some(_), .. }
    ));
    assert!(matches!(
        at(6)?,
        ChangeRequest::Snippet {
            action: EditAction::Create,
            ..
        }
    ));
    assert!(matches!(at(10)?, ChangeRequest::Routine { .. }));
    Ok(())
}

#[test]
fn malformed_changes_get_their_own_error() -> Result<(), String> {
    let parsed = parse_changes(&json!({ "changes": [
        { "type": "setting", "key": "tab_size", "value": 2 },
        { "type": "setting", "value": 2 },
        { "type": "unknown" },
        "not an object",
        { "type": "skill", "action": "delete", "name": "x", "text": "y" },
        { "type": "keybinding", "action": "quick_open" },
        { "type": "extension", "id": "x", "action": "explode" },
        { "type": "task", "action": "create", "name": "T", "command": 5 },
        { "type": "agent_profile", "action": "create", "active": "yes" },
    ]}))?;
    assert!(parsed.first().is_some_and(Result::is_ok));
    for (index, result) in parsed.iter().enumerate().skip(1) {
        assert!(result.is_err(), "change {index} should be refused");
    }
    assert!(
        parsed
            .get(2)
            .and_then(|result| result.as_ref().err())
            .is_some_and(|err| err.contains("Unknown change type"))
    );
    Ok(())
}

#[test]
fn the_whole_call_is_refused_without_changes_or_with_too_many() {
    assert!(parse_changes(&json!({})).is_err());
    assert!(parse_changes(&json!({ "changes": [] })).is_err());
    let many: Vec<_> = (0..=MAX_CHANGES)
        .map(|_| json!({ "type": "setting", "key": "tab_size", "value": 2 }))
        .collect();
    assert!(parse_changes(&json!({ "changes": many })).is_err());
}

#[test]
fn outcomes_report_each_change_in_order() {
    let value = outcomes_json(&[
        ChangeOutcome::plain(ChangeStatus::Applied),
        ChangeOutcome::new(ChangeStatus::Rejected, "unchecked"),
        ChangeOutcome::new(ChangeStatus::Invalid, "protected"),
    ]);
    let at = |pointer: &str| value.pointer(pointer).cloned();
    assert_eq!(at("/applied"), Some(json!(1)));
    assert_eq!(at("/rejected"), Some(json!(1)));
    assert_eq!(at("/invalid"), Some(json!(1)));
    assert_eq!(at("/results/1/status"), Some(json!("rejected")));
    assert_eq!(at("/results/2/detail"), Some(json!("protected")));
    assert!(at("/results/0/detail").is_none());
}

#[test]
fn reason_is_trimmed_and_capped() {
    assert_eq!(
        proposal_reason(&json!({ "reason": "  Python setup " })).as_deref(),
        Some("Python setup")
    );
    assert_eq!(proposal_reason(&json!({ "reason": "  " })), None);
    let long = "x".repeat(1000);
    assert_eq!(
        proposal_reason(&json!({ "reason": long })).map(|r| r.chars().count()),
        Some(300)
    );
}

fn tool_names(access: ToolAccess) -> Vec<String> {
    tool_definitions_for(access)
        .as_array()
        .map_or_else(Vec::new, |tools| {
            tools
                .iter()
                .filter_map(|tool| tool.get("name").and_then(|n| n.as_str()).map(str::to_owned))
                .collect()
        })
}

#[test]
fn propose_changes_is_listed_and_callable_only_with_its_group() {
    let propose = ToolAccess {
        propose: true,
        ..ToolAccess::INSPECT
    };
    let inspect = tool_names(ToolAccess::INSPECT);
    assert!(inspect.contains(&String::from("get_settings")));
    assert!(inspect.contains(&String::from("open_settings")));
    assert!(!inspect.contains(&String::from("propose_changes")));
    assert!(tool_names(propose).contains(&String::from("propose_changes")));

    assert!(!ToolAccess::INSPECT.allows("propose_changes"));
    assert!(propose.allows("propose_changes"));
    assert!(ToolAccess::INSPECT.allows("get_settings"));
    assert_eq!(ToolAccess::from_env(Some(&propose.to_env())), propose);

    let call = r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"propose_changes","arguments":{"changes":[]}}}"#;
    let mut called = false;
    let refused = handle_jsonrpc_line_for(call, "1", ToolAccess::INSPECT, &mut |_, _| {
        called = true;
        ToolCallOutcome::Ok(String::new())
    });
    assert!(!called);
    assert!(refused.is_some_and(|reply| reply.get("error").is_some()));

    let init = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#;
    let reply = handle_jsonrpc_line_for(init, "1", propose, &mut |_, _| {
        ToolCallOutcome::Ok(String::new())
    });
    let instructions = reply
        .as_ref()
        .and_then(|r| r.pointer("/result/instructions"))
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    assert!(instructions.contains("propose_changes"));
    assert!(instructions.contains("get_settings"));
}

#[test]
fn propose_changes_is_not_an_auto_approved_tool() {
    assert!(!is_builtin_tool("propose_changes"));
    assert!(!is_builtin_mcp_tool_name("mcp__cresoedit__propose_changes"));
    assert!(is_builtin_mcp_tool_name("mcp__cresoedit__get_settings"));
    assert!(is_propose_tool_name("mcp__cresoedit__propose_changes"));
    assert!(is_propose_tool_name("propose_changes"));
    assert!(!is_propose_tool_name("mcp__cresoedit__get_settings"));
}

#[test]
fn a_session_that_may_propose_waits_long_for_the_user() {
    let propose = ToolAccess {
        propose: true,
        ..ToolAccess::INSPECT
    };
    let server = build_launch_server(Path::new("/app"), Path::new("/s"), "t", propose, 60);
    assert_eq!(server.tool_timeout_secs, Some(PROPOSAL_WAIT_SECS));
    let server = build_launch_server(
        Path::new("/app"),
        Path::new("/s"),
        "t",
        ToolAccess::INSPECT,
        60,
    );
    assert_eq!(server.tool_timeout_secs, None);
}
