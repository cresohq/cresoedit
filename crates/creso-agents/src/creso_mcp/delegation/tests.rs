use creso_core::agent_delegation::{AgentDelegationSettings, DelegationTarget};
use creso_core::thinking::ThinkingLevel;
use serde_json::json;

use super::{
    DelegateRequest, DelegationOutcome, DelegationStatus, MAX_ANSWER_BYTES, MAX_CHANGED_FILES,
    MAX_TITLE_CHARS, ResolvedTarget, SelectionContext, resolve_targets, subagent_prompt, target_id,
    targets_json,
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
        enabled: true,
        provider: provider.to_owned(),
        profile: profile.map(str::to_owned),
        model: model.map(str::to_owned),
        roles: roles.iter().map(|role| (*role).to_owned()).collect(),
        effort: None,
    }
}

/// Picks with nothing limited and the chat's provider unknown.
fn select_target<'a>(
    targets: &'a [ResolvedTarget],
    request: &DelegateRequest,
) -> Result<&'a ResolvedTarget, super::SelectError> {
    let settings = AgentDelegationSettings::default();
    let context = SelectionContext {
        chat_provider: None,
        settings: &settings,
        problem: &|_| None,
        tried: &[],
    };
    super::select_target(targets, request, &context).map(|selection| selection.target)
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
    assert_eq!(target_id(ProviderId::Codex, None, None, None), "codex");
    assert_eq!(
        target_id(ProviderId::Codex, Some("codex-work"), None, None),
        "codex:codex-work"
    );
    assert_eq!(
        target_id(ProviderId::Codex, None, Some("gpt-5"), None),
        "codex@gpt-5"
    );
}

#[test]
fn agents_that_differ_only_in_effort_are_told_apart() {
    let with_effort = |value: &str, role: &str| DelegationTarget {
        effort: Some(ThinkingLevel {
            option: String::from("effort"),
            value: value.to_owned(),
        }),
        ..target("claude", None, Some("opus"), &[role])
    };
    let settings = settings(vec![
        with_effort("low", "fast"),
        with_effort("high", "review"),
        target("claude", None, Some("opus"), &["docs"]),
    ]);
    let targets = resolve_targets(&settings, &AgentProfilesConfig::default());
    let listing = targets_json(&targets, &settings, None, |_| None);
    let field = |index: usize, key: &str| {
        let value = listing.pointer(&format!("/targets/{index}/{key}"));
        value.and_then(|value| value.as_str()).map(str::to_owned)
    };
    for (index, id, agent, effort) in [
        (
            0,
            "claude@opus#effort=low",
            "opus · effort low",
            Some("low"),
        ),
        (
            1,
            "claude@opus#effort=high",
            "opus · effort high",
            Some("high"),
        ),
        (2, "claude@opus", "opus", None),
    ] {
        assert_eq!(field(index, "id").as_deref(), Some(id));
        assert!(field(index, "agent").is_some_and(|text| text.ends_with(agent)));
        assert_eq!(field(index, "effort").as_deref(), effort, "{id}");
    }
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
            background: false,
            read_only: false,
            files: Vec::new(),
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
        background: false,
        read_only: false,
        files: Vec::new(),
    };
    let pick =
        |target, role| select_target(&resolved, &request(target, role)).map(|t| t.id.clone());
    assert_eq!(pick(Some("codex"), None), Ok(String::from("codex")));
    assert_eq!(pick(None, Some("review")), Ok(String::from("codex")));
    assert_eq!(pick(None, None), Ok(String::from("cursor")));
    assert!(pick(Some("claude"), None).is_err_and(
        |e| matches!(e, super::SelectError::Rejected(text) if text.contains("cursor, codex"))
    ));
    assert!(pick(None, Some("docs")).is_err());
    assert!(select_target(&[], &request(None, None)).is_err());
}

#[test]
fn a_long_answer_is_cut_at_a_whole_character_and_marked() {
    let json_of = |answer: String| {
        DelegationOutcome {
            status: DelegationStatus::Completed,
            answer: Some(answer),
            ..DelegationOutcome::rejected("")
        }
        .to_json()
    };
    let fits = "x".repeat(MAX_ANSWER_BYTES);
    let value = json_of(fits.clone());
    assert_eq!(value.get("answer"), Some(&json!(fits)));
    assert_eq!(value.get("answer_truncated"), None);

    // The limit falls inside the two bytes of `ä`.
    let kept = "x".repeat(MAX_ANSWER_BYTES - 1);
    let value = json_of(format!("{kept}ä"));
    assert_eq!(value.get("answer"), Some(&json!(kept)));
    assert_eq!(value.get("answer_truncated"), Some(&json!(true)));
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
        details: super::RunDetails {
            run_id: 7,
            duration_seconds: 14,
            tool_calls: vec![String::from("Read file"); MAX_CHANGED_FILES + 1],
            usage: Some(json!({"tokens": 42, "cost": {"amount": 0.1, "currency": "USD"}})),
            overlap: vec![String::from("f0.rs")],
            read_only: true,
            note: Some(String::from("Retried")),
        },
    };
    let value = done.to_json();
    assert!(!done.is_error());
    assert_eq!(value.get("run_id"), Some(&json!(7)));
    assert_eq!(value.get("duration_seconds"), Some(&json!(14)));
    assert_eq!(value.get("more_tool_calls"), Some(&json!(1)));
    assert_eq!(value.pointer("/tool_calls/0"), Some(&json!("Read file")));
    assert_eq!(value.pointer("/usage/tokens"), Some(&json!(42)));
    assert_eq!(value.pointer("/usage/cost/amount"), Some(&json!(0.1)));
    assert_eq!(value.get("overlap"), Some(&json!(["f0.rs"])));
    assert_eq!(value.get("read_only_violation"), Some(&json!(true)));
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

    let skipped = DelegationOutcome::skipped("No agent ready");
    assert!(!skipped.is_error());
    assert_eq!(skipped.to_json().get("status"), Some(&json!("skipped")));
    assert_eq!(
        skipped.to_json().get("reason"),
        Some(&json!("No agent ready"))
    );
    assert!(skipped.to_json().get("error").is_none());

    let listing = targets_json(
        &resolved,
        &AgentDelegationSettings::default(),
        Some(ProviderId::Cursor),
        |_| None,
    );
    assert_eq!(
        listing.pointer("/targets/0/other_provider"),
        Some(&json!(false))
    );
    assert_eq!(listing.pointer("/targets/0/id"), Some(&json!("cursor")));
    assert_eq!(listing.get("max_parallel"), Some(&json!(2)));
    Ok(())
}

#[test]
fn subagent_prompt_forbids_further_delegation() -> Result<(), String> {
    let request = DelegateRequest::parse(
        &json!({"task": "Find the bug", "files": ["src/a.rs", "src/b.rs"], "read_only": true}),
    )?;
    let prompt = subagent_prompt(&request);
    assert!(prompt.contains("read-only"));
    assert!(prompt.contains("- src/a.rs\n- src/b.rs"));
    assert!(prompt.contains("cannot delegate"));
    assert!(prompt.ends_with("Find the bug"));
    Ok(())
}

#[test]
fn tool_access_controls_listing_and_calls() {
    let both = ToolAccess {
        inspect: true,
        delegate: true,
        propose: false,
        propose_mcp: false,
        live: false,
    };
    let delegate_only = ToolAccess {
        inspect: false,
        delegate: true,
        propose: false,
        propose_mcp: false,
        live: false,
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
    assert_eq!(names(delegate_only), super::DELEGATION_TOOLS);
    assert_eq!(names(both).len(), 7 + super::DELEGATION_TOOLS.len());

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

#[test]
fn switched_off_agents_are_never_selected_and_roles_require_read_only() -> Result<(), String> {
    let mut disabled = target("claude", None, None, &["docs"]);
    disabled.enabled = false;
    let settings = settings(vec![
        disabled,
        target("cursor", None, None, &["review", "legacy"]),
        target("codex", None, None, &["review"]),
    ]);
    let targets = resolve_targets(&settings, &AgentProfilesConfig::default());
    assert_eq!(targets.len(), 2);
    for args in [
        json!({"task": "x", "target": "claude"}),
        json!({"task": "x", "role": "docs"}),
    ] {
        assert!(select_target(&targets, &DelegateRequest::parse(&args)?).is_err());
    }
    let mut request =
        DelegateRequest::parse(&json!({"task": "x", "role": "Review", "read_only": false}))?;
    request.apply_role(&settings);
    assert!(request.read_only);
    assert_eq!(
        select_target(&targets, &request).map(|t| t.id.as_str()),
        Ok("codex")
    );
    request.target = Some("cursor".to_owned());
    assert!(select_target(&targets, &request).is_err());
    let list = targets_json(&targets, &settings, Some(ProviderId::Claude), |t| {
        (t.provider == ProviderId::Cursor).then(|| "trust".to_owned())
    });
    for (pointer, value) in [
        ("/targets/0/ready", json!(false)),
        ("/targets/0/problem", json!("trust")),
        ("/targets/0/read_only", json!(false)),
        ("/targets/0/role_definitions/0/read_only", json!(true)),
        ("/targets/0/role_definitions/1/description", json!("")),
        ("/targets/1/ready", json!(true)),
        ("/targets/1/read_only", json!(true)),
        ("/targets/1/other_provider", json!(true)),
    ] {
        assert_eq!(list.pointer(pointer), Some(&value));
    }
    assert!(list.pointer("/targets/1/problem").is_none());
    Ok(())
}

#[test]
fn trust_beats_generic_sign_in_hint_and_other_causes_are_preserved() {
    let trust =
        super::start_error("Workspace Trust Required (Try signing in via Settings → Providers)");
    assert!(trust.contains("Run `agent`"));
    assert!(!trust.contains("signing in"));
    assert!(super::start_error("authentication required").contains("Sign in"));
    assert!(super::start_error("CLI is not installed").contains("Install it"));
    assert_eq!(super::start_error("Unknown model"), "Unknown model");
}

#[test]
fn parse_controls_and_reject_malformed_arguments() -> Result<(), String> {
    use super::{DelegationRequest, WaitMode};
    let parse = DelegationRequest::parse;
    assert_eq!(
        parse("get_task_status", &json!({"run_id": 1}))?,
        DelegationRequest::Status(1)
    );
    assert_eq!(
        parse("cancel_task", &json!({"run_id": 2}))?,
        DelegationRequest::Cancel(2)
    );
    assert_eq!(
        parse(
            "continue_task",
            &json!({"run_id": 1, "message": " next ", "background": true})
        )?,
        DelegationRequest::Continue {
            run_id: 1,
            message: "next".to_owned(),
            background: true
        }
    );
    assert_eq!(
        parse(
            "wait_for_tasks",
            &json!({"run_ids": [2,1,1], "mode": "any", "timeout_seconds": 0})
        )?,
        DelegationRequest::Wait {
            run_ids: vec![1, 2],
            mode: WaitMode::Any,
            timeout_seconds: 0
        }
    );
    for (name, args) in [
        ("delegate_task", json!({"task":"x","read_only":"true"})),
        ("delegate_task", json!({"task":"x","files":[7]})),
        ("continue_task", json!({"run_id":1,"message":" "})),
        ("wait_for_tasks", json!({"run_ids":[]})),
        ("wait_for_tasks", json!({"run_ids":[1],"mode":"bad"})),
        (
            "wait_for_tasks",
            json!({"run_ids":[1],"timeout_seconds":86400}),
        ),
        ("cancel_task", json!({"run_id":0})),
    ] {
        assert!(parse(name, &args).is_err());
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn readiness_probes_default_and_custom_codex_accounts() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let cli = dir.path().join("codex");
    crate::test_support::write_script(
        &cli,
        r#"#!/bin/sh
IFS= read -r init || exit 1
printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{}}'
IFS= read -r initialized || exit 1
IFS= read -r request || exit 1
case "$request" in
    *account/read*) ;;
    *) exit 1 ;;
esac
case "$CODEX_HOME" in
    */custom-account) account='{"type":"apiKey"}' ;;
    *) account=null ;;
esac
printf '{"jsonrpc":"2.0","id":2,"result":{"account":%s}}\n' "$account"
IFS= read -r rest
"#,
    )?;
    let mut resolved = resolve_targets(
        &settings(vec![target("codex", None, None, &[])]),
        &AgentProfilesConfig::default(),
    );
    let mut codex = resolved.pop().ok_or("missing Codex target")?;
    let mut account = codex.profile.take().ok_or("missing profile")?;
    assert!(
        codex
            .readiness_problem(Some(&cli), dir.path())
            .is_some_and(|p| p.contains("Sign in"))
    );
    account.config_dir = Some(dir.path().join("custom-account"));
    codex.profile = Some(account);
    assert_eq!(codex.readiness_problem(Some(&cli), dir.path()), None);
    Ok(())
}

#[cfg(unix)]
#[test]
fn readiness_probes_cursor_trust_before_delegating() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let cli = dir.path().join("agent");
    crate::test_support::write_script(
        &cli,
        r#"#!/bin/sh
[ "$1" = acp ] || exit 1
IFS= read -r init || exit 1
printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1}}'
IFS= read -r request || exit 1
case "$request" in
    *session/new*) ;;
    *) exit 1 ;;
esac
printf '%s\n' '{"jsonrpc":"2.0","id":2,"error":{"code":-32600,"message":"Workspace Trust Required"}}'
IFS= read -r rest
"#,
    )?;
    let mut resolved = resolve_targets(
        &settings(vec![target("cursor", None, None, &[])]),
        &AgentProfilesConfig::default(),
    );
    let cursor = resolved.pop().ok_or("missing Cursor target")?;
    assert_eq!(
        cursor.readiness_problem(Some(&cli), dir.path()).as_deref(),
        Some(crate::workspace_trust::WORKSPACE_TRUST_HINT)
    );
    Ok(())
}
