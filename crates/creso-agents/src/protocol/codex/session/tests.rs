use std::path::Path;

use super::policy::{codex_approval_policy, codex_sandbox_policy};
use super::*;
use crate::ProviderId;
use crate::test_fixtures::launch_spec;

#[test]
fn sandbox_policy_enables_network_for_workspace_write() {
    let cwd = PathBuf::from("/tmp/project");
    let policy = codex_sandbox_policy(&cwd, true, SessionAccess::Interactive);
    assert_eq!(
        policy.get("type").and_then(Value::as_str),
        Some("workspaceWrite")
    );
    assert_eq!(
        policy.get("networkAccess").and_then(Value::as_bool),
        Some(true)
    );
    assert_eq!(
        policy
            .get("writableRoots")
            .and_then(Value::as_array)
            .and_then(|roots| roots.first())
            .and_then(Value::as_str),
        Some("/tmp/project")
    );

    let thread = codex_thread_start_params(&cwd, false, SessionAccess::Interactive, &[]);
    assert_eq!(
        thread.get("sandbox").and_then(Value::as_str),
        Some("workspace-write")
    );
    assert_eq!(
        thread.get("approvalPolicy").and_then(Value::as_str),
        Some("on-request")
    );

    let oneshot = codex_thread_start_params(&cwd, true, SessionAccess::Interactive, &[]);
    assert_eq!(
        oneshot.get("sandbox").and_then(Value::as_str),
        Some("read-only")
    );
    assert_eq!(
        oneshot.get("approvalPolicy").and_then(Value::as_str),
        Some("never")
    );
}

#[test]
fn read_only_delegation_keeps_search_tools_but_forbids_writes_on_every_turn() {
    let cwd = PathBuf::from("/tmp/project");
    let thread = codex_thread_start_params(&cwd, false, SessionAccess::ReadOnly, &[]);
    assert_eq!(thread.get("sandbox"), Some(&json!("read-only")));
    assert_eq!(thread.get("approvalPolicy"), Some(&json!("never")));
    let config = policy::read_only_config(
        &json!({"config": {"mcp_servers": {"notes": { "enabled": true }}}}),
    );
    assert_eq!(
        config.pointer("/mcp_servers/notes/enabled"),
        Some(&Value::Bool(false))
    );
    assert_eq!(
        config.get("features.multi_agent"),
        Some(&Value::Bool(false))
    );
    assert!(config.get("features.shell_tool").is_none());
    let confirm = |sandbox| {
        policy::confirmed_access(SessionAccess::ReadOnly, false, &json!({"sandbox":sandbox}))
    };
    assert_eq!(
        confirm(json!({"type":"readOnly"})),
        Ok(SessionAccess::ReadOnly)
    );
    assert!(confirm(json!({"type":"workspaceWrite"})).is_err());
    assert!(confirm(Value::Null).is_err());
    assert_eq!(
        codex_sandbox_policy(&cwd, true, SessionAccess::ReadOnly)
            .get("type")
            .and_then(Value::as_str),
        Some("readOnly")
    );
}

#[test]
fn unattended_runs_with_full_access_and_never_asks() {
    let cwd = PathBuf::from("/tmp/worktree");
    let thread = codex_thread_start_params(&cwd, false, SessionAccess::Unattended, &[]);
    assert_eq!(
        thread.get("sandbox").and_then(Value::as_str),
        Some("danger-full-access")
    );
    assert_eq!(
        thread.get("approvalPolicy").and_then(Value::as_str),
        Some("never")
    );
    assert_eq!(
        codex_sandbox_policy(&cwd, false, SessionAccess::Unattended)
            .get("type")
            .and_then(Value::as_str),
        Some("dangerFullAccess")
    );
    assert_eq!(codex_approval_policy(SessionAccess::Unattended), "never");
    assert_eq!(
        codex_approval_policy(SessionAccess::Interactive),
        "on-request"
    );
}

#[test]
fn an_effort_the_model_lacks_falls_back() {
    let mut spec = launch_spec(ProviderId::Codex, "codex", "/tmp");
    for (offers, wanted, used) in [
        (&["low", "medium", "high"][..], "low", "low"),
        (&["medium", "high"], "low", "medium"),
        (&["high", "xhigh"], "low", "xhigh"),
        (&[], "low", "low"),
    ] {
        let models = parse_codex_models(&json!({ "data": [{
            "id": "m",
            "supportedReasoningEfforts": offers
                .iter()
                .map(|effort| json!({ "reasoningEffort": effort }))
                .collect::<Vec<_>>(),
            "defaultReasoningEffort": "xhigh",
        }]}));
        spec.initial_config
            .insert(String::from("reasoning_effort"), wanted.to_owned());
        let effort = resolve_codex_initial_effort(&spec, &models, "m");
        assert_eq!(effort, used, "{offers:?}");
    }
}

#[test]
fn initial_effort_prefers_saved_reasoning_value() {
    let mut spec = launch_spec(ProviderId::Codex, "codex", "/tmp");
    assert_eq!(resolve_codex_initial_effort(&spec, &[], ""), "medium");
    spec.initial_config
        .insert(String::from("reasoning_effort"), String::from("high"));
    assert_eq!(resolve_codex_initial_effort(&spec, &[], ""), "high");
    spec.initial_config
        .insert(String::from("reasoning_effort"), String::from("turbo"));
    assert_eq!(resolve_codex_initial_effort(&spec, &[], ""), "medium");
    spec.oneshot_text = true;
    assert_eq!(resolve_codex_initial_effort(&spec, &[], ""), "low");
}

#[test]
fn config_read_params_carry_the_cwd_as_a_string() {
    let params = codex_config_read_params(Path::new("/project"));
    assert_eq!(params.get("cwd").and_then(Value::as_str), Some("/project"));
    assert_eq!(
        params.get("includeLayers").and_then(Value::as_bool),
        Some(false)
    );
}

#[cfg(unix)]
#[test]
fn config_read_params_accept_a_non_utf8_cwd() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let cwd = Path::new(OsStr::from_bytes(b"/tmp/caf\xe9"));
    let params = codex_config_read_params(cwd);
    assert_eq!(
        params.get("cwd").and_then(Value::as_str),
        Some("/tmp/caf\u{fffd}")
    );
    let thread = codex_thread_start_params(cwd, false, SessionAccess::Interactive, &[]);
    assert_eq!(
        thread.get("cwd").and_then(Value::as_str),
        Some("/tmp/caf\u{fffd}")
    );
}

#[test]
fn threads_add_mcp_servers_except_oneshot_ones() {
    let cwd = PathBuf::from("/tmp/project");
    let servers = [crate::McpServer {
        key: String::from("notes"),
        command: String::from("/bin/notes"),
        args: Vec::new(),
        env: vec![(String::from("TOKEN"), String::from("t"))],
        tool_timeout_secs: None,
    }];
    let thread = codex_thread_start_params(&cwd, false, SessionAccess::Interactive, &servers);
    assert_eq!(
        thread.pointer("/config/mcp_servers.notes/env/TOKEN"),
        Some(&json!("t"))
    );
    assert!(thread.get("config").is_some());
    assert!(
        codex_thread_start_params(&cwd, false, SessionAccess::Interactive, &[])
            .get("config")
            .is_none()
    );
    let oneshot = codex_thread_start_params(&cwd, true, SessionAccess::Interactive, &servers);
    assert!(
        oneshot
            .get("config")
            .and_then(Value::as_object)
            .is_some_and(|config| !config.keys().any(|key| key.starts_with("mcp_servers")))
    );
}

#[test]
fn developer_instructions_keep_the_users_own_and_add_ours() {
    let effective = json!({"config": {"developer_instructions": "Own."}});
    let text = |access, extra| policy::developer_instructions(&effective, access, extra);

    let chat = text(SessionAccess::Interactive, Some("Global.")).unwrap_or_default();
    assert!(chat.starts_with("Own.\n\nPrefer apply_patch"), "{chat}");
    assert!(chat.ends_with("\n\nGlobal."), "{chat}");

    // A read-only subagent gets the global instructions, but nothing about editing.
    assert_eq!(
        text(SessionAccess::ReadOnly, Some("Global.")).as_deref(),
        Some("Own.\n\nGlobal.")
    );
    assert_eq!(text(SessionAccess::ReadOnly, None), None);
    assert_eq!(
        policy::developer_instructions(&Value::Null, SessionAccess::Interactive, None),
        None
    );
}

#[test]
fn interactive_sessions_name_the_user_as_reviewer_in_every_request() {
    let cwd = Path::new("/tmp/project");
    for (access, oneshot, reviewer) in [
        (SessionAccess::Interactive, false, Some("user")),
        (SessionAccess::Unattended, false, None),
        (SessionAccess::ReadOnly, false, None),
        (SessionAccess::ReadOnly, true, None),
    ] {
        let start = codex_thread_start_params(cwd, oneshot, access, &[]);
        let resume = policy::codex_thread_resume_params(&start, "thr-1");
        let turn = policy::codex_turn_start_params("thr-1", &[], cwd, false, access, "", "");
        assert_eq!(resume.get("threadId"), Some(&json!("thr-1")));
        for (method, params) in [
            ("thread/start", &start),
            ("thread/resume", &resume),
            ("turn/start", &turn),
        ] {
            assert_eq!(
                params.get("approvalsReviewer").and_then(Value::as_str),
                reviewer,
                "{method} with {access:?}, oneshot: {oneshot}"
            );
            assert_eq!(
                params.get("approvalPolicy").and_then(Value::as_str),
                Some(codex_approval_policy(access)),
                "{method} with {access:?}, oneshot: {oneshot}"
            );
        }
    }
}

#[test]
fn turns_name_the_model_and_effort_only_when_chosen() {
    let cwd = Path::new("/tmp/project");
    let access = SessionAccess::Interactive;
    let input = [json!({ "type": "text", "text": "Hi" })];
    let turn = |model, effort| {
        policy::codex_turn_start_params("thr-1", &input, cwd, true, access, model, effort)
    };
    let chosen = turn("gpt", "high");
    assert_eq!(chosen.get("threadId"), Some(&json!("thr-1")));
    assert_eq!(chosen.get("input"), Some(&json!(input)));
    assert_eq!(chosen.get("model"), Some(&json!("gpt")));
    assert_eq!(chosen.get("effort"), Some(&json!("high")));
    assert_eq!(
        chosen.get("sandboxPolicy"),
        Some(&codex_sandbox_policy(cwd, true, access))
    );
    let unset = turn("", "");
    assert!(unset.get("model").is_none() && unset.get("effort").is_none());
}

#[test]
fn only_a_named_other_reviewer_of_an_interactive_thread_is_refused() {
    use SessionAccess::{Interactive, ReadOnly, Unattended};
    for (access, reviewer, refused) in [
        (Interactive, json!("user"), false),
        (Interactive, Value::Null, false),
        (Interactive, json!("auto_review"), true),
        (Interactive, json!("guardian_subagent"), true),
        (ReadOnly, json!("auto_review"), false),
        (Unattended, json!("auto_review"), false),
    ] {
        let thread = json!({ "approvalsReviewer": reviewer });
        assert_eq!(
            policy::ask_refusal(access, &thread).is_some(),
            refused,
            "{access:?} with {reviewer}"
        );
    }
}
