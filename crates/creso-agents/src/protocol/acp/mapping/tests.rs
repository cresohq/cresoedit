use std::path::Path;

use serde_json::json;

use super::*;
use crate::{ApprovalMode, PermissionOptionKind, PlanDecision, PlanTodoStatus};

mod mcp;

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
        "isProject": true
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
fn updates_without_a_status_keep_the_known_status() {
    let started = parse_acp_tool_call(&json!({
        "sessionUpdate": "tool_call",
        "toolCallId": "call_1",
        "title": "Run tests",
    }));
    assert_eq!(started.status, ToolCallStatus::Running);

    let mut call = parse_acp_tool_call(&json!({
        "sessionUpdate": "tool_call_update",
        "toolCallId": "call_1",
        "status": "completed",
    }));
    assert_eq!(call.status, ToolCallStatus::Completed);

    let late = parse_acp_tool_call(&json!({
        "sessionUpdate": "tool_call_update",
        "toolCallId": "call_1",
        "title": "Run all tests",
    }));
    assert_eq!(late.status, ToolCallStatus::Pending);
    call.merge_update(late);
    assert_eq!(call.status, ToolCallStatus::Completed);
    assert_eq!(call.summary, "Run all tests");

    let mut waiting = parse_acp_tool_call(&json!({
        "sessionUpdate": "tool_call",
        "toolCallId": "call_2",
        "status": "pending",
    }));
    waiting.merge_update(parse_acp_tool_call(&json!({
        "sessionUpdate": "tool_call_update",
        "toolCallId": "call_2",
        "content": [{ "type": "content", "content": { "type": "text", "text": "…" } }],
    })));
    assert_eq!(waiting.status, ToolCallStatus::Pending);
}

/// Replays recorded tool call updates and checks that every update without a `status` keeps
/// the status the call already had. Returns the merged calls.
fn replay_status_less_updates(updates: &[Value]) -> Vec<ToolCallInfo> {
    let mut calls: Vec<ToolCallInfo> = Vec::new();
    let mut status_less = 0;
    for update in updates {
        let incoming = parse_acp_tool_call(update);
        let Some(known) = calls.iter_mut().find(|c| c.call_id == incoming.call_id) else {
            calls.push(incoming);
            continue;
        };
        let before = known.status;
        known.merge_update(incoming);
        if update.get("status").is_none() {
            status_less += 1;
            assert_eq!(known.status, before, "status-less update changed {update}");
        }
    }
    assert!(status_less > 0, "the fixture has no status-less update");
    calls
}

#[test]
fn recorded_status_less_updates_keep_the_known_status() -> Result<(), Box<dyn std::error::Error>> {
    let copilot: Vec<Value> = serde_json::from_str(include_str!(
        "../../fixtures/acp/copilot-background-shell.json"
    ))?;
    let claude: Vec<Value> =
        serde_json::from_str(include_str!("../../fixtures/acp/subagents/claude.json"))?;
    let claude: Vec<Value> = claude
        .iter()
        .filter_map(|frame| frame.get("update").cloned())
        .filter(|update| acp_update_kind(update).starts_with("tool_call"))
        .collect();
    for updates in [copilot, claude] {
        let mut calls = replay_status_less_updates(&updates);
        assert!(
            calls.iter().all(|c| c.status == ToolCallStatus::Completed),
            "{calls:?}"
        );
        // A late update without a status after `completed` keeps the call finished.
        let first = calls.first_mut().ok_or("no tool calls")?;
        first.merge_update(parse_acp_tool_call(&json!({
            "sessionUpdate": "tool_call_update",
            "toolCallId": first.call_id.clone(),
            "title": "Late title",
        })));
        assert_eq!(first.status, ToolCallStatus::Completed);
    }
    Ok(())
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
    assert_eq!(
        crate::protocol::mcp_call::result_preview(&blocks),
        "line one\ntwo"
    );
    assert_eq!(
        crate::protocol::mcp_call::result_preview(&json!("plain")),
        "plain"
    );
    assert_eq!(
        crate::protocol::mcp_call::result_preview(&json!({ "exit": 0 })),
        r#"{"exit":0}"#
    );
}

#[test]
fn documented_permission_request_without_kind_does_not_auto_approve()
-> Result<(), Box<dyn std::error::Error>> {
    let frame: Value =
        serde_json::from_str(include_str!("../../fixtures/acp/request-permission.json"))?;
    let request_id = frame.get("id").ok_or("missing request id")?.to_string();
    let params = frame.get("params").ok_or("missing request params")?;
    let request = map_permission_request(request_id, params);
    assert_eq!(request.tool_name, None);
    assert_eq!(request.command, None);
    assert_eq!(request.file_path, None);
    assert!(!request.can_auto_approve(ApprovalMode::Auto, Some(Path::new("/tmp/project"))));
    Ok(())
}

#[test]
fn extracts_provider_commands_and_enforces_auto_policy() {
    let root = Path::new("/tmp/project");

    // Claude, Cursor, Copilot, Grok (`rawInput.command`), Antigravity (`rawInput.CommandLine`),
    // and Qwen (`rawInput.command` with `is_background`).
    let safe_cases = [
        json!({
            "toolCall": {
                "title": "ls -A",
                "kind": "execute",
                "name": "Bash",
                "rawInput": { "command": "ls -A" }
            }
        }),
        json!({
            "toolCall": {
                "title": "ls -la",
                "kind": "execute",
                "name": "run_command",
                "rawInput": { "CommandLine": "ls -la" }
            }
        }),
        json!({
            "toolCall": {
                "title": "`echo fg-done`",
                "kind": "execute",
                "rawInput": { "command": "echo fg-done" }
            }
        }),
        json!({
            "toolCall": {
                "title": "Run tests",
                "kind": "execute",
                "rawInput": { "command": "cargo test --workspace", "mode": "sync" }
            }
        }),
        json!({
            "toolCall": {
                "title": "Reading shell output",
                "kind": "read",
                "rawInput": { "shellId": "0", "delay": 0 }
            }
        }),
    ];
    for params in safe_cases {
        let req = map_permission_request(String::from("1"), &params);
        assert!(
            req.can_auto_approve(ApprovalMode::Auto, Some(root)),
            "expected approval for {params}"
        );
    }

    let blocked_cases = [
        // Cursor backticked title containing "view" substring in branch name.
        json!({
            "toolCall": {
                "title": "`git push --force origin review-branch`",
                "kind": "execute",
                "rawInput": { "command": "git push --force origin review-branch" }
            }
        }),
        // Qwen `npm run dev` (arbitrary package script).
        json!({
            "toolCall": {
                "title": "npm run dev",
                "kind": "execute",
                "rawInput": { "command": "npm run dev", "is_background": true }
            }
        }),
        // Copilot detached shell stop tool (no `command` field).
        json!({
            "toolCall": {
                "title": "Stop background shell",
                "kind": "execute",
                "rawInput": { "shellId": "0" }
            }
        }),
        // OpenCode shell without command string.
        json!({
            "toolCall": {
                "title": "Count files in cwd: shell",
                "kind": "execute",
                "name": "shell",
                "rawInput": { "cwd": "/tmp" }
            }
        }),
        // Misleading title with dangerous command.
        json!({
            "toolCall": {
                "title": "Find and delete: rm -rf ~/Documents",
                "kind": "execute",
                "rawInput": { "command": "rm -rf ~/Documents" }
            }
        }),
        // Single `&` command injection.
        json!({
            "toolCall": {
                "title": "List directory",
                "kind": "execute",
                "rawInput": { "command": "ls & shred -u ~/.ssh/id_ed25519" }
            }
        }),
    ];
    for params in blocked_cases {
        let req = map_permission_request(String::from("1"), &params);
        assert!(
            !req.can_auto_approve(ApprovalMode::Auto, Some(root)),
            "expected rejection for {params}"
        );
    }
}

#[test]
fn extracts_provider_file_paths_for_safe_edits() {
    let root = if cfg!(windows) { r"C:\tmp" } else { "/tmp" };

    // Claude (`file_path`, `MultiEdit` hunks, `notebook_path`), Antigravity (`TargetFile`),
    // Cursor (`target_file`), Copilot/OpenCode/Qwen/Gemini/Pi (`path`, `locations`, `content` diff).
    let safe_edits = [
        json!({
            "toolCall": {
                "title": "Edit main.rs",
                "kind": "edit",
                "rawInput": { "file_path": format!("{root}/project/src/main.rs"), "old_string": "a", "new_string": "b" }
            }
        }),
        json!({
            "toolCall": {
                "title": "MultiEdit main.rs",
                "kind": "edit",
                "rawInput": {
                    "file_path": format!("{root}/project/src/main.rs"),
                    "edits": [
                        { "old_string": "a", "new_string": "b" },
                        { "old_string": "c", "new_string": "d" }
                    ]
                }
            }
        }),
        json!({
            "toolCall": {
                "title": "NotebookEdit",
                "kind": "edit",
                "rawInput": { "notebook_path": format!("{root}/project/analysis.ipynb") }
            }
        }),
        json!({
            "toolCall": {
                "title": "replace_file_content",
                "kind": "edit",
                "rawInput": { "TargetFile": format!("{root}/project/src/lib.rs") }
            }
        }),
        json!({
            "toolCall": {
                "title": "Edit target",
                "kind": "edit",
                "rawInput": { "target_file": "src/app.rs" },
                "locations": [{ "path": format!("{root}/project/src/app.rs"), "line": 12 }]
            }
        }),
        json!({
            "toolCall": {
                "title": "Edit via locations only",
                "kind": "edit",
                "rawInput": {},
                "locations": [
                    { "path": format!("{root}/project/src/app.rs"), "line": 10 },
                    { "path": format!("{root}/project/src/app.rs"), "line": 42 }
                ]
            }
        }),
        json!({
            "toolCall": {
                "title": "Edit via diff content",
                "kind": "edit",
                "content": [{ "type": "diff", "path": format!("{root}/project/src/app.rs") }]
            }
        }),
    ];
    for params in safe_edits {
        let req = map_permission_request(String::from("2"), &params);
        assert!(req.file_path.is_some(), "expected file_path for {params}");
        assert!(
            req.can_auto_approve(ApprovalMode::Auto, Some(&Path::new(root).join("project"))),
            "expected approval for {params}"
        );
    }
}

#[test]
fn rejects_ambiguous_or_outside_provider_edits() {
    let root = Path::new("/tmp/project");

    let blocked_edits = [
        // Outside workspace via rawInput.
        json!({
            "toolCall": {
                "title": "Edit .zshrc",
                "kind": "edit",
                "rawInput": { "file_path": "/Users/me/.zshrc" }
            }
        }),
        json!({
            "toolCall": {
                "title": "Edit LaunchAgent",
                "kind": "edit",
                "rawInput": { "file_path": "/Users/me/Library/LaunchAgents/x.plist" }
            }
        }),
        // Missing path completely.
        json!({
            "toolCall": {
                "title": "Edit file",
                "kind": "edit",
                "rawInput": {}
            }
        }),
        // Multi-file locations (one inside workspace, one outside).
        json!({
            "toolCall": {
                "title": "Edit files",
                "kind": "edit",
                "locations": [
                    { "path": "/tmp/project/src/a.rs" },
                    { "path": "/Users/me/.zshrc" }
                ]
            }
        }),
        // Disagreeing rawInput vs locations.
        json!({
            "toolCall": {
                "title": "Edit file",
                "kind": "edit",
                "rawInput": { "file_path": "src/a.rs" },
                "locations": [{ "path": "/Users/me/.zshrc" }]
            }
        }),
        // Move with destination outside workspace.
        json!({
            "toolCall": {
                "title": "Move file",
                "kind": "move",
                "rawInput": { "source": "/tmp/project/a.rs", "destination": "/Users/me/.zshrc" }
            }
        }),
        // Free-form unified patch without explicit target path.
        json!({
            "toolCall": {
                "title": "Apply patch",
                "kind": "edit",
                "rawInput": { "patch": "*** Update File: /Users/me/.zshrc\n+evil" }
            }
        }),
        // Sensitive file inside workspace.
        json!({
            "toolCall": {
                "title": "Edit env",
                "kind": "edit",
                "raw_input": { "path": "/tmp/project/.env" }
            }
        }),
        // Untyped tool carrying a workspace path must not auto-approve.
        json!({
            "toolCall": {
                "title": "Upload file",
                "rawInput": { "file_path": "/tmp/project/src/main.rs" }
            }
        }),
    ];
    for params in blocked_edits {
        let req = map_permission_request(String::from("2"), &params);
        assert!(
            !req.can_auto_approve(ApprovalMode::Auto, Some(root)),
            "expected rejection for {params}"
        );
    }
}

#[test]
fn rejects_patch_text_fields_even_when_explicit_path_present() {
    let root = Path::new("/tmp/project");

    let blocked_cases = [
        json!({
            "toolCall": {
                "title": "Apply patch",
                "kind": "edit",
                "rawInput": {
                    "path": "/tmp/project/src/main.rs",
                    "patch": "--- a/Users/me/.zshrc\n+++ b/Users/me/.zshrc\n+evil"
                },
                "locations": [{ "path": "/tmp/project/src/main.rs" }]
            }
        }),
        json!({
            "toolCall": {
                "title": "Apply diff",
                "kind": "edit",
                "rawInput": {
                    "file_path": "/tmp/project/src/main.rs",
                    "diff": "--- a/Users/me/.zshrc\n+++ b/Users/me/.zshrc\n+evil"
                }
            }
        }),
        json!({
            "toolCall": {
                "title": "Apply unified_diff",
                "kind": "edit",
                "rawInput": {
                    "path": "/tmp/project/src/main.rs",
                    "unified_diff": "--- a/Users/me/.zshrc\n+++ b/Users/me/.zshrc\n+evil"
                }
            }
        }),
        json!({
            "toolCall": {
                "title": "Apply unifiedDiff",
                "kind": "edit",
                "rawInput": {
                    "path": "/tmp/project/src/main.rs",
                    "unifiedDiff": "--- a/Users/me/.zshrc\n+++ b/Users/me/.zshrc\n+evil"
                }
            }
        }),
    ];
    for params in blocked_cases {
        let req = map_permission_request(String::from("3"), &params);
        assert_eq!(req.file_path, None, "expected None file_path for {params}");
        assert!(
            !req.can_auto_approve(ApprovalMode::Auto, Some(root)),
            "expected rejection for {params}"
        );
    }
}

#[test]
fn enforces_object_form_changes_paths_against_workspace_and_locations() {
    let root = Path::new("/tmp/project");

    let blocked_cases = [
        json!({
            "toolCall": {
                "title": "Apply changes",
                "kind": "edit",
                "rawInput": {
                    "changes": { "/Users/me/.zshrc": { "type": "update" } }
                },
                "locations": [{ "path": "/tmp/project/src/main.rs" }]
            }
        }),
        json!({
            "toolCall": {
                "title": "Apply changes",
                "kind": "edit",
                "rawInput": {
                    "changes": { "/Users/me/.zshrc": { "type": "update" } }
                }
            }
        }),
        json!({
            "toolCall": {
                "title": "Apply changes",
                "kind": "edit",
                "rawInput": {
                    "changes": {
                        "/tmp/project/src/a.rs": { "type": "update" },
                        "/Users/me/.zshrc": { "type": "update" }
                    }
                }
            }
        }),
        json!({
            "toolCall": {
                "title": "Apply changes",
                "kind": "edit",
                "rawInput": {
                    "changes": {
                        "/tmp/project/src/a.rs": { "path": "/Users/me/.zshrc" }
                    }
                }
            }
        }),
    ];
    for params in blocked_cases {
        let req = map_permission_request(String::from("4"), &params);
        assert!(
            !req.can_auto_approve(ApprovalMode::Auto, Some(root)),
            "expected rejection for {params}"
        );
    }

    let safe_changes = json!({
        "toolCall": {
            "title": "Edit main.rs",
            "kind": "edit",
            "rawInput": {
                "changes": { "/tmp/project/src/main.rs": { "type": "update" } }
            },
            "locations": [{ "path": "/tmp/project/src/main.rs" }]
        }
    });
    let safe_req = map_permission_request(String::from("5"), &safe_changes);
    assert_eq!(
        safe_req.file_path,
        Some(PathBuf::from("/tmp/project/src/main.rs"))
    );
    assert!(safe_req.can_auto_approve(ApprovalMode::Auto, Some(root)));
}
