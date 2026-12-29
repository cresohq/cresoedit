use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::sync::Arc;

use serde_json::{Value, json};
use tempfile::tempdir;

use super::model::{
    AgentSnapshotEntry, AgentStatus, CallerIdentity, CursorSnapshot, DiagnosticSeverity,
    DiagnosticSnapshot, DiagnosticsSnapshot, EditorSnapshot, OpenTabSnapshot, SelectionSnapshot,
    filter_and_format_agents, format_activity_time, format_diagnostics, format_editor_state,
    resolve_repo_identity, same_repository, truncate_utf8,
};
use super::protocol::{ToolCallOutcome, handle_jsonrpc_line};
#[cfg(unix)]
use super::transport::{McpSocketServer, call_socket};
use super::transport::{TokenCheck, TokenStore};
use super::{
    CRESOEDIT_MCP_SERVER_KEY, INACTIVE_AGENT_MAX_AGE_SECS, MAX_DIAGNOSTICS,
    MAX_EDITED_FILES_PER_AGENT, MAX_OPEN_TABS, MAX_SELECTION_BYTES, TOOL_GET_DIAGNOSTICS,
    TOOL_GET_DOC, TOOL_GET_EDITOR_STATE, TOOL_LIST_ACTIVE_AGENTS, TOOL_SEARCH_DOCS,
    build_launch_server, is_builtin_mcp_tool_name,
};
use crate::mcp::redact_message;

#[test]
fn initialize_includes_instructions_and_tools_have_readonly_annotations() {
    let init = handle_jsonrpc_line(
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}"#,
        "3.2.0",
        &mut |_, _| ToolCallOutcome::Ok(String::new()),
    );
    let init = init.as_ref();
    assert_eq!(
        init.and_then(|v| v.pointer("/result/protocolVersion")),
        Some(&json!("2025-03-26"))
    );
    assert_eq!(
        init.and_then(|v| v.pointer("/result/serverInfo/name")),
        Some(&json!(CRESOEDIT_MCP_SERVER_KEY))
    );
    let instructions = init
        .and_then(|v| v.pointer("/result/instructions"))
        .and_then(Value::as_str)
        .unwrap_or("");
    assert!(instructions.contains(TOOL_LIST_ACTIVE_AGENTS));
    assert!(instructions.contains(TOOL_GET_EDITOR_STATE));
    assert!(instructions.contains(TOOL_GET_DIAGNOSTICS));
    assert!(instructions.contains(TOOL_SEARCH_DOCS));
    assert!(instructions.contains(TOOL_GET_DOC));

    assert_eq!(
        handle_jsonrpc_line(
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            "3.2.0",
            &mut |_, _| ToolCallOutcome::Ok(String::new()),
        ),
        None
    );

    let list = handle_jsonrpc_line(
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
        "3.2.0",
        &mut |_, _| ToolCallOutcome::Ok(String::new()),
    );
    let tools = list
        .as_ref()
        .and_then(|v| v.pointer("/result/tools"))
        .and_then(Value::as_array);
    assert_eq!(tools.map(Vec::len), Some(7));
    if let Some(tools) = tools {
        let names: Vec<&str> = tools
            .iter()
            .filter_map(|tool| tool.get("name").and_then(Value::as_str))
            .collect();
        assert_eq!(
            names,
            vec![
                TOOL_LIST_ACTIVE_AGENTS,
                TOOL_GET_EDITOR_STATE,
                TOOL_GET_DIAGNOSTICS,
                TOOL_SEARCH_DOCS,
                TOOL_GET_DOC,
                super::setup::TOOL_GET_SETTINGS,
                super::setup::TOOL_OPEN_SETTINGS,
            ]
        );
        for tool in tools {
            assert_eq!(
                tool.pointer("/annotations/readOnlyHint"),
                Some(&json!(true))
            );
            assert_eq!(
                tool.pointer("/annotations/idempotentHint"),
                Some(&json!(true))
            );
            assert_eq!(
                tool.pointer("/annotations/openWorldHint"),
                Some(&json!(false))
            );
        }
    }
}

#[test]
fn rejects_unknown_tools_and_methods_and_malformed_json() {
    let bad_tool = handle_jsonrpc_line(
        r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"get_git_status"}}"#,
        "3.2.0",
        &mut |_, _| ToolCallOutcome::Ok(String::new()),
    );
    assert_eq!(
        bad_tool.as_ref().and_then(|v| v.pointer("/error/code")),
        Some(&json!(-32602))
    );

    let unknown_method = handle_jsonrpc_line(
        r#"{"jsonrpc":"2.0","id":4,"method":"resources/list"}"#,
        "3.2.0",
        &mut |_, _| ToolCallOutcome::Ok(String::new()),
    );
    assert_eq!(
        unknown_method
            .as_ref()
            .and_then(|v| v.pointer("/error/code")),
        Some(&json!(-32601))
    );

    let parse_err = handle_jsonrpc_line("{not-json", "3.2.0", &mut |_, _| {
        ToolCallOutcome::Ok(String::new())
    });
    assert_eq!(
        parse_err.as_ref().and_then(|v| v.pointer("/error/code")),
        Some(&json!(-32700))
    );
}

#[test]
fn builtin_mcp_name_matching_accepts_only_known_cresoedit_tools() {
    assert!(is_builtin_mcp_tool_name(
        "mcp__cresoedit__list_active_agents"
    ));
    assert!(is_builtin_mcp_tool_name("mcp__cresoedit__get_editor_state"));
    assert!(is_builtin_mcp_tool_name("mcp__cresoedit__get_diagnostics"));
    assert!(is_builtin_mcp_tool_name("cresoedit/list_active_agents"));
    assert!(is_builtin_mcp_tool_name("cresoedit:get_editor_state"));
    assert!(is_builtin_mcp_tool_name("cresoedit.get_diagnostics"));

    assert!(!is_builtin_mcp_tool_name("mcp__cresoedit__run_shell"));
    assert!(!is_builtin_mcp_tool_name("mcp__other__list_active_agents"));
    assert!(!is_builtin_mcp_tool_name("list_active_agents"));
    assert!(!is_builtin_mcp_tool_name("mcp__cresoedit__get_git_status"));
}

#[test]
fn token_store_verifies_revokes_disables_and_redacts() -> Result<(), Box<dyn Error>> {
    let store = TokenStore::new(true);
    let caller = CallerIdentity {
        chat_id: String::from("claude-1"),
        project_root: PathBuf::from("/repo"),
        cwd: PathBuf::from("/repo"),
        access: super::ToolAccess::INSPECT,
    };
    let token = store.register(caller.clone())?;
    assert_eq!(token.len(), 64);
    assert_eq!(store.verify(&token), TokenCheck::Valid(caller.clone()));
    assert_eq!(store.verify("wrong-token"), TokenCheck::Invalid);
    std::thread::scope(|scope| {
        let early = scope.spawn(|| store.verify_soon("told-later"));
        let mut other = caller.clone();
        other.chat_id = String::from("told");
        store.allow(String::from("told-later"), other.clone());
        assert_eq!(early.join().ok(), Some(TokenCheck::Valid(other)));
    });
    assert_eq!(store.verify(""), TokenCheck::Invalid);

    // Re-registering the same chat replaces the prior token so reconnects never leak tokens.
    let replaced = store.register(caller.clone())?;
    assert_ne!(replaced, token);
    assert_eq!(store.verify(&token), TokenCheck::Invalid);
    assert_eq!(store.verify(&replaced), TokenCheck::Valid(caller));
    let token = replaced;

    // Ensure token is redacted in Debug output and traced MCP launch messages.
    let server = build_launch_server(
        Path::new("/Applications/CresoEdit.app/Contents/MacOS/cresoedit"),
        Path::new("/tmp/creso-mcp/mcp.sock"),
        &token,
        super::ToolAccess::INSPECT,
        900,
    );
    let debug = format!("{server:?}");
    assert!(!debug.contains(&token));
    let traced = json!({
        "method": "session/new",
        "params": {
            "mcpServers": crate::mcp::acp_mcp_servers(&[server]),
        }
    });
    let redacted = redact_message(&traced).map(|v| v.to_string());
    assert!(
        redacted
            .as_deref()
            .is_some_and(|text| !text.contains(&token))
    );

    store.revoke_chat(Path::new("/repo"), "claude-1");
    assert_eq!(store.verify(&token), TokenCheck::Invalid);

    let token2 = store.register(CallerIdentity {
        chat_id: String::from("claude-2"),
        project_root: PathBuf::from("/repo"),
        cwd: PathBuf::from("/repo"),
        access: super::ToolAccess::INSPECT,
    })?;
    store.disable_and_clear();
    assert_eq!(store.verify(&token2), TokenCheck::Disabled);
    Ok(())
}

#[cfg(unix)]
#[test]
fn unix_socket_server_round_trips_and_handles_stop_cleanly() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let tokens = Arc::new(TokenStore::new(true));
    let caller = CallerIdentity {
        chat_id: String::from("codex-1"),
        project_root: PathBuf::from("/repo"),
        cwd: PathBuf::from("/repo"),
        access: super::ToolAccess::INSPECT,
    };
    let token = tokens.register(caller)?;

    let mut server = McpSocketServer::start_in(
        dir.path(),
        Arc::clone(&tokens),
        Arc::new(|caller, tool, _args| ToolCallOutcome::Ok(format!("{}:{tool}", caller.chat_id))),
    )?;
    let socket = server.socket_path().to_path_buf();

    let ok = call_socket(&socket, &token, TOOL_LIST_ACTIVE_AGENTS, &json!({}));
    assert_eq!(
        ok,
        ToolCallOutcome::Ok(format!("codex-1:{TOOL_LIST_ACTIVE_AGENTS}"))
    );

    let rejected = call_socket(&socket, "stale-token", TOOL_LIST_ACTIVE_AGENTS, &json!({}));
    assert!(rejected.is_error());
    assert!(rejected.text().contains("token"));

    // A token without the delegation grant cannot start a delegated run.
    let refused = call_socket(&socket, &token, "delegate_task", &json!({ "task": "x" }));
    assert!(refused.is_error());
    assert!(refused.text().contains("not available"));

    server.stop();
    let after_stop = call_socket(&socket, &token, TOOL_LIST_ACTIVE_AGENTS, &json!({}));
    assert!(after_stop.is_error());
    assert!(after_stop.text().contains("disabled"));
    Ok(())
}

#[test]
fn same_repository_matches_main_repo_and_linked_worktree() -> Result<(), Box<dyn Error>> {
    let root = tempdir()?;
    let main_repo = root.path().join("repo");
    let git_dir = main_repo.join(".git");
    let wt_git_dir = git_dir.join("worktrees").join("issue-447");
    let worktree = root.path().join("repo-wt");
    let other_repo = root.path().join("other");

    fs::create_dir_all(&wt_git_dir)?;
    fs::create_dir_all(&worktree)?;
    fs::create_dir_all(other_repo.join(".git"))?;

    fs::write(git_dir.join("HEAD"), "ref: refs/heads/main\n")?;
    fs::write(
        worktree.join(".git"),
        format!("gitdir: {}\n", wt_git_dir.display()),
    )?;
    fs::write(wt_git_dir.join("commondir"), "../..\n")?;
    fs::write(wt_git_dir.join("HEAD"), "ref: refs/heads/agent/447-mcp\n")?;
    fs::write(
        other_repo.join(".git").join("HEAD"),
        "0123456789abcdef0123456789abcdef01234567\n",
    )?;

    let main_id = resolve_repo_identity(&main_repo);
    let wt_id = resolve_repo_identity(&worktree);
    let other_id = resolve_repo_identity(&other_repo);

    assert_eq!(main_id.branch.as_deref(), Some("main"));
    assert_eq!(wt_id.branch.as_deref(), Some("agent/447-mcp"));
    assert_eq!(other_id.branch.as_deref(), Some("detached@0123456"));

    assert!(same_repository(&main_repo, &main_id, &worktree, &wt_id));
    assert!(!same_repository(
        &main_repo,
        &main_id,
        &other_repo,
        &other_id
    ));
    Ok(())
}

fn make_test_agent(
    id: &str,
    status: AgentStatus,
    project: &Path,
    cwd: &Path,
    updated_at_secs: u64,
) -> AgentSnapshotEntry {
    AgentSnapshotEntry {
        chat_id: id.to_owned(),
        title: format!("Title {id}"),
        provider: String::from("Claude Code"),
        model: Some(String::from("claude-sonnet")),
        status,
        project_root: project.to_path_buf(),
        cwd: cwd.to_path_buf(),
        branch: None,
        edited_files: vec![format!("src/{id}.rs")],
        updated_at_secs,
        archived: false,
        ephemeral: false,
    }
}

fn setup_repo_and_worktree(root: &Path) -> Result<(PathBuf, PathBuf, PathBuf), Box<dyn Error>> {
    let main_repo = root.join("repo");
    let git_dir = main_repo.join(".git");
    let wt_git_dir = git_dir.join("worktrees").join("pilot-1");
    let worktree = root.join("repo-pilot");
    let other_repo = root.join("other");

    fs::create_dir_all(&wt_git_dir)?;
    fs::create_dir_all(&worktree)?;
    fs::create_dir_all(other_repo.join(".git"))?;
    fs::write(git_dir.join("HEAD"), "ref: refs/heads/main\n")?;
    fs::write(
        worktree.join(".git"),
        format!("gitdir: {}\n", wt_git_dir.display()),
    )?;
    fs::write(wt_git_dir.join("commondir"), "../..\n")?;
    fs::write(wt_git_dir.join("HEAD"), "ref: refs/heads/pilot/42\n")?;
    fs::write(
        other_repo.join(".git").join("HEAD"),
        "ref: refs/heads/dev\n",
    )?;
    Ok((main_repo, worktree, other_repo))
}

#[test]
fn filters_repo_archived_ephemeral_and_two_hour_inactivity() -> Result<(), Box<dyn Error>> {
    let root = tempdir()?;
    let (main_repo, worktree, other_repo) = setup_repo_and_worktree(root.path())?;
    let now = 1_765_880_000_u64;
    let max_age = INACTIVE_AGENT_MAX_AGE_SECS;

    let mut archived = make_test_agent(
        "archived-recent",
        AgentStatus::Idle,
        &main_repo,
        &main_repo,
        now - 10,
    );
    archived.archived = true;
    let mut ephemeral = make_test_agent(
        "ephemeral-1",
        AgentStatus::Working,
        &main_repo,
        &main_repo,
        now - 5,
    );
    ephemeral.ephemeral = true;

    let agents = vec![
        make_test_agent(
            "self-1",
            AgentStatus::Idle,
            &main_repo,
            &main_repo,
            now - max_age - 600,
        ),
        make_test_agent(
            "pilot-working",
            AgentStatus::Working,
            &main_repo,
            &worktree,
            now - max_age - 300,
        ),
        make_test_agent(
            "recent-idle",
            AgentStatus::Idle,
            &main_repo,
            &main_repo,
            now - max_age,
        ),
        make_test_agent(
            "stale-idle",
            AgentStatus::Idle,
            &main_repo,
            &main_repo,
            now - max_age - 1,
        ),
        make_test_agent(
            "stale-failed",
            AgentStatus::Failed,
            &main_repo,
            &main_repo,
            now - max_age - 120,
        ),
        archived,
        ephemeral,
        make_test_agent(
            "other-repo",
            AgentStatus::Working,
            &other_repo,
            &other_repo,
            now - 5,
        ),
    ];

    let caller = CallerIdentity {
        chat_id: String::from("self-1"),
        project_root: main_repo.clone(),
        cwd: main_repo,
        access: super::ToolAccess::INSPECT,
    };
    let output = filter_and_format_agents(&agents, &caller, now);
    let ids: Vec<&str> = output
        .get("agents")
        .and_then(Value::as_array)
        .map_or_default(|list| {
            list.iter()
                .filter_map(|item| item.get("chat_id").and_then(Value::as_str))
                .collect()
        });

    assert_eq!(ids, vec!["self-1", "pilot-working", "recent-idle"]);
    assert_eq!(
        output.pointer("/agents/0/is_calling_chat"),
        Some(&json!(true))
    );
    assert_eq!(output.pointer("/agents/1/branch"), Some(&json!("pilot/42")));
    assert_eq!(
        output.pointer("/agents/1/is_calling_chat"),
        Some(&json!(false))
    );
    Ok(())
}

#[test]
fn formats_activity_time_iso8601_and_relative() {
    let now = 1_765_880_000_u64;
    assert_eq!(
        format_activity_time(0, now),
        (None, String::from("unknown"))
    );

    let (iso_just_now, rel_just_now) = format_activity_time(now - 30, now);
    assert!(iso_just_now.as_deref().is_some_and(|s| s.ends_with('Z')));
    assert_eq!(rel_just_now, "just now");

    let (_, rel_one_min) = format_activity_time(now - 60, now);
    assert_eq!(rel_one_min, "1 minute ago");

    let (_, rel_five_min) = format_activity_time(now - 5 * 60, now);
    assert_eq!(rel_five_min, "5 minutes ago");

    let (_, rel_one_hour) = format_activity_time(now - 3600, now);
    assert_eq!(rel_one_hour, "1 hour ago");

    let (_, rel_two_hours) = format_activity_time(now - 7200, now);
    assert_eq!(rel_two_hours, "2 hours ago");
}

#[test]
fn caps_editor_selection_and_tabs_safely() {
    let emoji = "🦀".repeat(5000);
    let (short, truncated) = truncate_utf8(&emoji, MAX_SELECTION_BYTES);
    assert!(truncated);
    assert!(short.len() <= MAX_SELECTION_BYTES);
    assert_eq!(short.len() % 4, 0);

    let editor = EditorSnapshot {
        project_root: PathBuf::from("/repo"),
        window_open: true,
        active_file: Some(String::from("src/lib.rs")),
        cursor: Some(CursorSnapshot {
            line: 10,
            column: 4,
        }),
        selection: Some(SelectionSnapshot {
            start: CursorSnapshot {
                line: 10,
                column: 1,
            },
            end: CursorSnapshot {
                line: 10,
                column: 20,
            },
            text: emoji,
            truncated: false,
        }),
        open_tabs: (0..MAX_OPEN_TABS + 15)
            .map(|i| OpenTabSnapshot {
                path: format!("src/f{i}.rs"),
                unsaved: i == 0,
                active: i == 0,
            })
            .collect(),
    };
    let formatted = format_editor_state(&editor);
    assert_eq!(
        formatted.pointer("/selection/truncated"),
        Some(&json!(true))
    );
    assert_eq!(
        formatted
            .get("open_tabs")
            .and_then(Value::as_array)
            .map(Vec::len),
        Some(MAX_OPEN_TABS)
    );
    assert_eq!(formatted.get("open_tabs_truncated"), Some(&json!(15)));

    let closed_editor = format_editor_state(&EditorSnapshot {
        project_root: PathBuf::from("/repo-wt"),
        window_open: false,
        active_file: None,
        cursor: None,
        selection: None,
        open_tabs: Vec::new(),
    });
    assert_eq!(closed_editor.get("window_open"), Some(&json!(false)));
}

#[test]
fn caps_diagnostics_and_edited_files_safely() {
    let diagnostics = DiagnosticsSnapshot {
        window_open: true,
        items: (0..MAX_DIAGNOSTICS + 20)
            .map(|i| DiagnosticSnapshot {
                absolute_path: PathBuf::from(if i % 2 == 0 {
                    "/repo/src/a.rs"
                } else {
                    "/repo/src/b.rs"
                }),
                display_path: String::from(if i % 2 == 0 { "src/a.rs" } else { "src/b.rs" }),
                line: i + 1,
                column: 1,
                severity: DiagnosticSeverity::Error,
                message: format!("err {i}"),
                code: Some(String::from("E0001")),
                source: String::from("rust-analyzer"),
            })
            .collect(),
    };
    let all = format_diagnostics(&diagnostics, None, Path::new("/repo"));
    assert_eq!(all.get("total_count"), Some(&json!(MAX_DIAGNOSTICS + 20)));
    assert_eq!(all.get("truncated_count"), Some(&json!(20)));
    assert_eq!(
        all.get("diagnostics")
            .and_then(Value::as_array)
            .map(Vec::len),
        Some(MAX_DIAGNOSTICS)
    );

    let filtered = format_diagnostics(&diagnostics, Some("src/a.rs"), Path::new("/repo"));
    assert_eq!(
        filtered.get("total_count"),
        Some(&json!(usize::midpoint(MAX_DIAGNOSTICS, 20)))
    );

    let big_agent = AgentSnapshotEntry {
        chat_id: String::from("c-1"),
        title: String::from("Many edits"),
        provider: String::from("Codex"),
        model: None,
        status: AgentStatus::Working,
        project_root: PathBuf::from("/nonexistent-repo"),
        cwd: PathBuf::from("/nonexistent-repo"),
        branch: None,
        edited_files: (0..MAX_EDITED_FILES_PER_AGENT + 12)
            .map(|i| format!("file_{i}.rs"))
            .collect(),
        updated_at_secs: 1_765_880_000,
        archived: false,
        ephemeral: false,
    };
    let caller = CallerIdentity {
        chat_id: String::from("c-1"),
        project_root: PathBuf::from("/nonexistent-repo"),
        cwd: PathBuf::from("/nonexistent-repo"),
        access: super::ToolAccess::INSPECT,
    };
    let res = filter_and_format_agents(&[big_agent], &caller, 1_765_880_000);
    assert_eq!(
        res.pointer("/agents/0/edited_files")
            .and_then(Value::as_array)
            .map(Vec::len),
        Some(MAX_EDITED_FILES_PER_AGENT)
    );
    assert_eq!(
        res.pointer("/agents/0/edited_files_truncated"),
        Some(&json!(12))
    );
}

#[test]
fn chats_working_in_the_background_stay_listed_as_active() {
    let repo = PathBuf::from("/nonexistent/creso-background");
    let now = 1_765_880_000_u64;
    let stale = now - INACTIVE_AGENT_MAX_AGE_SECS - 1;
    let agents = [
        make_test_agent("busy", AgentStatus::Background, &repo, &repo, stale),
        make_test_agent("done", AgentStatus::Idle, &repo, &repo, stale),
    ];
    let caller = CallerIdentity {
        chat_id: String::from("self-1"),
        project_root: repo.clone(),
        cwd: repo,
        access: super::ToolAccess::INSPECT,
    };
    let output = filter_and_format_agents(&agents, &caller, now);
    assert_eq!(output.pointer("/agents/0/chat_id"), Some(&json!("busy")));
    assert_eq!(
        output.pointer("/agents/0/status"),
        Some(&json!("background"))
    );
    assert_eq!(output.pointer("/agents/1"), None);
}
