use std::collections::BTreeMap;

use super::*;
use crate::ProviderId;

#[test]
fn sandbox_policy_enables_network_for_workspace_write() {
    let cwd = PathBuf::from("/tmp/project");
    let policy = codex_sandbox_policy(&cwd, true, false, false);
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

    let thread = codex_thread_start_params(&cwd, false, false, &[]);
    assert_eq!(
        thread.get("sandbox").and_then(Value::as_str),
        Some("workspace-write")
    );
    assert_eq!(
        thread.get("approvalPolicy").and_then(Value::as_str),
        Some("on-request")
    );

    let oneshot = codex_thread_start_params(&cwd, true, false, &[]);
    assert_eq!(
        oneshot.get("sandbox").and_then(Value::as_str),
        Some("read-only")
    );
    assert_eq!(
        oneshot.get("approvalPolicy").and_then(Value::as_str),
        Some("never")
    );
    assert_eq!(
        codex_sandbox_policy(&cwd, true, true, false)
            .get("type")
            .and_then(Value::as_str),
        Some("readOnly")
    );
}

#[test]
fn unattended_runs_with_full_access_and_never_asks() {
    let cwd = PathBuf::from("/tmp/worktree");
    let thread = codex_thread_start_params(&cwd, false, true, &[]);
    assert_eq!(
        thread.get("sandbox").and_then(Value::as_str),
        Some("danger-full-access")
    );
    assert_eq!(
        thread.get("approvalPolicy").and_then(Value::as_str),
        Some("never")
    );
    assert_eq!(
        codex_sandbox_policy(&cwd, false, false, true)
            .get("type")
            .and_then(Value::as_str),
        Some("dangerFullAccess")
    );
    assert_eq!(codex_approval_policy(false, true), "never");
    assert_eq!(codex_approval_policy(false, false), "on-request");
}

#[test]
fn initial_effort_prefers_saved_reasoning_value() {
    let mut spec = SessionLaunchSpec {
        provider: ProviderId::Codex,
        binary: PathBuf::from("codex"),
        profile: None,
        cwd: PathBuf::from("/tmp"),
        resume_remote_id: None,
        initial_model: None,
        initial_config: BTreeMap::new(),
        approval_mode: crate::ApprovalMode::Ask,
        codex_network_access: true,
        oneshot_text: false,
        unattended: false,
        extra_env: Vec::new(),
        restore_cwd: None,
        mcp_servers: Vec::new(),
    };
    assert_eq!(resolve_codex_initial_effort(&spec), "medium");
    spec.initial_config
        .insert(String::from("reasoning_effort"), String::from("high"));
    assert_eq!(resolve_codex_initial_effort(&spec), "high");
    spec.initial_config
        .insert(String::from("reasoning_effort"), String::from("turbo"));
    assert_eq!(resolve_codex_initial_effort(&spec), "medium");
    spec.oneshot_text = true;
    assert_eq!(resolve_codex_initial_effort(&spec), "low");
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
    let thread = codex_thread_start_params(cwd, false, false, &[]);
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
    let thread = codex_thread_start_params(&cwd, false, false, &servers);
    assert_eq!(
        thread.pointer("/config/mcp_servers.notes/env/TOKEN"),
        Some(&json!("t"))
    );
    assert!(thread.get("config").is_some());
    assert!(
        codex_thread_start_params(&cwd, false, false, &[])
            .get("config")
            .is_none()
    );
    let oneshot = codex_thread_start_params(&cwd, true, false, &servers);
    assert!(
        oneshot
            .get("config")
            .and_then(Value::as_object)
            .is_some_and(|config| !config.keys().any(|key| key.starts_with("mcp_servers")))
    );
}
