use creso_core::agent_delegation::{AgentDelegationSettings, DelegationTarget};
use serde_json::json;

use super::{
    DelegateRequest, DelegationOutcome, DelegationStatus, MAX_CHANGED_FILES, MAX_TITLE_CHARS,
    ResolvedTarget, resolve_targets, select_target, subagent_prompt, target_id, targets_json,
};
use crate::creso_mcp::protocol::{handle_jsonrpc_line_for, tool_definitions_for};
use crate::creso_mcp::{ToolAccess, is_builtin_mcp_tool_name};
use crate::{AgentProfilesConfig, ProviderId};

fn target(
    provider: &str,
    profile: Option<&str>,
    model: Option<&str>,
    roles: &[&str],
) -> DelegationTarget {
    DelegationTarget {
        provider: provider.to_owned(),
        profile: profile.map(str::to_owned),
        model: model.map(str::to_owned),
        roles: roles.iter().map(|role| (*role).to_owned()).collect(),
    }
}

fn settings(targets: Vec<DelegationTarget>) -> AgentDelegationSettings {
    AgentDelegationSettings {
        enabled: true,
        targets,
        ..AgentDelegationSettings::default()
    }
}

#[test]
fn allowlist_keeps_only_configured_enabled_targets() {
    let mut profiles = AgentProfilesConfig::default();
    profiles.set_provider_enabled(ProviderId::Qwen, false);
    let settings = settings(vec![
        target("cursor", None, None, &["fast"]),
        target(
            "claude",
            Some("claude-default"),
            Some("haiku"),
            &["fast", "review"],
        ),
        // A profile that no longer exists: never fall back to another account.
        target("codex", Some("codex-gone"), None, &[]),
        // A profile of another provider.
        target("codex", Some("claude-default"), None, &[]),
        // Turned off provider and unknown provider.
        target("qwen", None, None, &[]),
        target("mystery", None, None, &[]),
        // Duplicate id.
        target("cursor", None, None, &["review"]),
    ]);
    let resolved = resolve_targets(&settings, &profiles);
    let ids: Vec<&str> = resolved.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, vec!["cursor", "claude:claude-default@haiku"]);
    let claude = resolved.get(1);
    assert_eq!(
        claude
            .and_then(|t| t.profile.as_ref())
            .map(|p| p.id.as_str()),
        Some("claude-default")
    );
    assert_eq!(
        claude.map(ResolvedTarget::label).as_deref(),
        Some("Claude Code · Default · haiku")
    );
    // Without a profile id the provider's active profile is used.
    assert_eq!(
        resolved
            .first()
            .and_then(|t| t.profile.as_ref())
            .map(|p| p.id.as_str()),
        Some("cursor-default")
    );
}

#[test]
fn target_ids_are_stable() {
    assert_eq!(target_id(ProviderId::Codex, None, None), "codex");
    assert_eq!(
        target_id(ProviderId::Codex, Some("codex-work"), None),
        "codex:codex-work"
    );
    assert_eq!(
        target_id(ProviderId::Codex, None, Some("gpt-5")),
        "codex@gpt-5"
    );
}

#[test]
fn request_parsing_checks_task_and_reads_options() {
    assert!(DelegateRequest::parse(&json!({})).is_err());
    assert!(DelegateRequest::parse(&json!({ "task": "   " })).is_err());
    let huge = "x".repeat(super::MAX_TASK_BYTES + 1);
    assert!(DelegateRequest::parse(&json!({ "task": huge })).is_err());

    let request = DelegateRequest::parse(&json!({
        "task": "\n  Review the diff\nand list bugs",
        "role": "Review",
        "target": " ",
    }));
    assert_eq!(
        request,
        Ok(DelegateRequest {
            task: String::from("Review the diff\nand list bugs"),
            title: String::from("Review the diff"),
            target: None,
            role: Some(String::from("review")),
        })
    );
    let long_title = "t".repeat(200);
    let titled = DelegateRequest::parse(&json!({ "task": "x", "title": long_title }));
    assert_eq!(titled.map(|r| r.title.chars().count()), Ok(MAX_TITLE_CHARS));
}

#[test]
fn target_selection_by_id_role_or_default() {
    let profiles = AgentProfilesConfig::default();
    let resolved = resolve_targets(
        &settings(vec![
            target("cursor", None, None, &["fast"]),
            target("codex", None, None, &["review"]),
        ]),
        &profiles,
    );
    let request = |target: Option<&str>, role: Option<&str>| DelegateRequest {
        task: String::from("t"),
        title: String::from("t"),
        target: target.map(str::to_owned),
        role: role.map(str::to_owned),
    };
    let pick =
        |target, role| select_target(&resolved, &request(target, role)).map(|t| t.id.clone());
    assert_eq!(pick(Some("codex"), None), Ok(String::from("codex")));
    assert_eq!(pick(None, Some("review")), Ok(String::from("codex")));
    assert_eq!(pick(None, None), Ok(String::from("cursor")));
    assert!(pick(Some("claude"), None).is_err_and(|e| e.contains("cursor, codex")));
    assert!(pick(None, Some("docs")).is_err());
    assert!(select_target(&[], &request(None, None)).is_err());
}

#[test]
fn outcome_json_carries_status_answer_files_and_error() -> Result<(), String> {
    let profiles = AgentProfilesConfig::default();
    let resolved = resolve_targets(
        &settings(vec![target("cursor", None, None, &[])]),
        &profiles,
    );
    let cursor = resolved.first().ok_or("cursor target missing")?;
    let done = DelegationOutcome {
        status: DelegationStatus::Completed,
        agent: cursor.label(),
        target: cursor.id.clone(),
        answer: Some(String::from("All good")),
        changed_files: (0..MAX_CHANGED_FILES + 3)
            .map(|i| format!("f{i}.rs"))
            .collect(),
        error: None,
    };
    let value = done.to_json();
    assert!(!done.is_error());
    assert_eq!(value.get("status"), Some(&json!("completed")));
    assert_eq!(value.get("answer"), Some(&json!("All good")));
    assert_eq!(value.get("more_changed_files"), Some(&json!(3)));
    assert_eq!(
        value
            .get("changed_files")
            .and_then(|f| f.as_array())
            .map(Vec::len),
        Some(MAX_CHANGED_FILES)
    );
    assert!(value.get("error").is_none());

    let failed = DelegationOutcome::failed(cursor, "not signed in");
    assert!(failed.is_error());
    assert_eq!(failed.to_json().get("error"), Some(&json!("not signed in")));
    for (status, wire) in [
        (DelegationStatus::Cancelled, "cancelled"),
        (DelegationStatus::TimedOut, "timed_out"),
        (DelegationStatus::Failed, "failed"),
    ] {
        let outcome = DelegationOutcome {
            status,
            ..done.clone()
        };
        assert!(outcome.is_error());
        assert_eq!(outcome.to_json().get("status"), Some(&json!(wire)));
    }

    let listing = targets_json(&resolved, &AgentDelegationSettings::default());
    assert_eq!(listing.pointer("/targets/0/id"), Some(&json!("cursor")));
    assert_eq!(listing.get("max_parallel"), Some(&json!(2)));
    Ok(())
}

#[test]
fn subagent_prompt_forbids_further_delegation() {
    let prompt = subagent_prompt("Find the bug");
    assert!(prompt.contains("cannot delegate"));
    assert!(prompt.ends_with("Find the bug"));
}

#[test]
fn tool_access_controls_listing_and_calls() {
    let both = ToolAccess {
        inspect: true,
        delegate: true,
        propose: false,
    };
    let delegate_only = ToolAccess {
        inspect: false,
        delegate: true,
        propose: false,
    };
    let names = |access| {
        tool_definitions_for(access)
            .as_array()
            .map_or_else(Vec::new, |tools| {
                tools
                    .iter()
                    .filter_map(|tool| tool.get("name").and_then(|n| n.as_str()).map(str::to_owned))
                    .collect::<Vec<_>>()
            })
    };
    assert!(!names(ToolAccess::INSPECT).contains(&String::from("delegate_task")));
    assert_eq!(
        names(delegate_only),
        vec!["list_delegation_targets", "delegate_task"]
    );
    assert_eq!(names(both).len(), 9);

    assert!(!ToolAccess::INSPECT.allows("delegate_task"));
    assert!(delegate_only.allows("delegate_task"));
    assert!(!delegate_only.allows("get_editor_state"));
    assert_eq!(ToolAccess::from_env(Some(&both.to_env())), both);
    assert_eq!(ToolAccess::from_env(None), ToolAccess::INSPECT);
    assert!(ToolAccess::from_env(Some("")).is_empty());
    assert!(is_builtin_mcp_tool_name("mcp__cresoedit__delegate_task"));

    let mut called = false;
    let call = r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"delegate_task","arguments":{"task":"x"}}}"#;
    let refused = handle_jsonrpc_line_for(call, "1", ToolAccess::INSPECT, &mut |_, _| {
        called = true;
        super::super::protocol::ToolCallOutcome::Ok(String::new())
    });
    assert!(!called);
    assert!(refused.is_some_and(|reply| reply.get("error").is_some()));

    let init = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#;
    let reply = handle_jsonrpc_line_for(init, "1", delegate_only, &mut |_, _| {
        super::super::protocol::ToolCallOutcome::Ok(String::new())
    });
    let instructions = reply
        .as_ref()
        .and_then(|r| r.pointer("/result/instructions"))
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    assert!(instructions.contains("delegate_task"));
    assert!(!instructions.contains("list_active_agents"));
}
