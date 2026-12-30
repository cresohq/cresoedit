//! The desktop the fixtures are recorded from: one project where everything the API can tell is set.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use creso_agents::chat_files::ChatFiles;
use creso_agents::{ArchivedChat, StoredChat};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tempfile::TempDir;

use crate::{
    AccountUsageResponse, ArchivedChatSnapshot, ChatDetailDto, FileMatchDto, HostThemeDto,
    PromptCommandsDto, ProviderModelsDto, RemoteBridge, RoutineAction, RoutineAnswer, RoutineError,
    WorkspaceSnapshot,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub(super) const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

fn read<T: DeserializeOwned>(value: Value) -> Result<T> {
    Ok(serde_json::from_value(value)?)
}

/// Shows the desktop to phones. The folder has its project and archived chat; keep it as long as `bridge`.
pub(in crate::server) fn seed(bridge: &RemoteBridge) -> Result<TempDir> {
    let archive = tempfile::tempdir()?;
    std::fs::create_dir_all(archive.path().join("shop/src"))?;
    std::fs::write(archive.path().join("shop/src/cart.rs"), "")?;
    bridge.sync_workspaces(workspaces(chat(waiting())?, "main", archive.path())?);
    bridge.sync_pilot("ws-1", "shop", read(pilot("running"))?);
    bridge.sync_routines("ws-1", Some(read(json!([routine("r-1", false)]))?));
    let line = json!({"who": "you", "text": "How is the cart?"});
    let conversation = json!({"id": "talk1", "agent": "Codex", "lines": [line]});
    bridge.live_conversations().save(&mut read(conversation)?)?;
    bridge.set_planned_messages_enabled(true);
    bridge.set_read_aloud_enabled(true);
    bridge.set_host_theme(theme("dark-one", true)?);
    bridge.set_themes(vec![theme("dark-one", true)?, theme("light-one", false)?]);
    Ok(archive)
}

pub(super) fn commands() -> Result<PromptCommandsDto> {
    read(json!({
        "commands": [
            {"name": "compact", "description": "Shorten the conversation", "input_hint": null},
            {"name": "review", "description": "Review changes", "input_hint": "pull request"}
        ],
        "skills": [{"name": "tests", "description": "Write tests first."}]
    }))
}

pub(super) fn files() -> Result<Vec<FileMatchDto>> {
    read(json!([
        {"path": "src/cart.rs", "folder": false},
        {"path": "src", "folder": true}
    ]))
}

pub(super) fn workspaces(
    chat: ChatDetailDto,
    branch: &str,
    archive: &Path,
) -> Result<BTreeMap<String, WorkspaceSnapshot>> {
    let snapshot = WorkspaceSnapshot {
        overview: Some(read(json!({
            "id": "ws-1", "name": "shop", "path": "/home/dev/shop", "active_chat_count": 1,
            "archived_chat_count": 1, "working_count": 1, "approval_count": 1, "setup_count": 1, "error_count": 0,
            "git_branch": branch, "git_dirty_count": 4, "window_open": true, "pinned": true
        }))?),
        root_path: archive.join("shop"),
        active_chats: vec![chat],
        archived_chats: Arc::new(vec![archived(archive)?]),
        git: Some(read(json!({
            "is_repo": true, "branch": branch, "detached": false, "upstream": "origin/main",
            "ahead": 2, "behind": 1, "in_merge": true, "in_rebase": false,
            "staged": [{"path": "src/new.rs", "original_path": "src/old.rs", "badge": "R", "is_submodule": false}],
            "unstaged": [{"path": "src/lib.rs", "original_path": null, "badge": "M", "is_submodule": false}],
            "untracked": [{"path": "notes.md", "original_path": null, "badge": "?", "is_submodule": false}],
            "conflicted": [{"path": "Cargo.toml", "original_path": null, "badge": "U", "is_submodule": false}]
        }))?),
        providers: read(json!([
            {"provider": "claude", "display_name": "Claude Code", "installed": true, "default_model": "opus",
             "profiles": [{"id": null, "label": "Default"}, {"id": "work", "label": "Work"}]},
            {"provider": "codex", "display_name": "Codex", "installed": false, "default_model": null, "profiles": []}
        ]))?,
    };
    Ok(BTreeMap::from([(String::from("ws-1"), snapshot)]))
}

pub(super) fn chat(value: Value) -> Result<ChatDetailDto> {
    read(value)
}

/// The chat while its agent waits for an approval.
pub(super) fn waiting() -> Value {
    json!({
        "summary": {
            "chat_id": "chat-1", "workspace_id": "ws-1", "provider": "claude",
            "provider_label": "Claude Code", "profile_label": "Work", "title": "Coupons", "marked": true,
            "selected_model": "opus", "run_state": "waiting_for_approval", "has_pending_permission": true,
            "has_pending_plan": true, "has_pending_setup": true, "archived": false, "message_count": 2, "updated_at_secs": 1_800_000_000,
            "last_error": "Connection lost", "background_task_count": 1,
            "background_wakeup": {"at_secs": 1_800_000_600, "reason": "check CI"},
            "usage_limit_continue_at_secs": 1_800_003_600
        },
        "messages": [question(), answer("Here is", true)],
        "models": [{"id": "opus", "display_name": "Opus", "description": null, "is_default": true}],
        "config_options": [{
            "id": "effort", "category": "thought_level", "label": "Effort", "current_value": "high",
            "choices": [{"value": "high", "label": "High"}]
        }],
        "pending_permission": {
            "request_id": "perm-1", "title": "Run a command", "detail": "Runs the tests",
            "tool_name": "Bash", "command": "cargo test", "file_path": "/home/dev/shop/Cargo.toml",
            "options": [
                {"option_id": "allow", "label": "Allow", "kind": "AllowOnce"},
                {"option_id": "always", "label": "Always Allow", "kind": "AllowAlways"},
                {"option_id": "reject", "label": "Reject", "kind": "RejectOnce"},
                {"option_id": "never", "label": "Never", "kind": "RejectAlways"}
            ]
        },
        "pending_plan": plan("pending"),
        "rejection_reason_for": "plan-1",
        "pending_setup": setup(),
        "setup_answered": "setup-0",
        "queued_prompts": ["Then the tests"],
        "queue_items": [{"id": 7, "text": "Then the tests", "attachment_count": 1, "sending": false}],
        "scheduled_items": [
            {"id": 3, "text": "Good morning", "attachment_count": 1, "send_at_secs": 1_800_010_000}
        ],
        "connecting_prompt_id": 7,
        "offers_steering": true,
        "can_steer": true,
        "background_tasks": [{
            "id": "task-1", "name": "dev server", "kind": "shell", "description": "npm run dev",
            "label": "Shell · npm run dev", "can_stop": true, "state": "running"
        }],
        "supports_images": true,
        "approval_mode": "ask",
        "switch": {
            "accounts": [{"id": "work", "label": "Work", "current": true}],
            "api_key": {"uses_api_key": false, "key_available": true, "key_label": "API key"},
            "providers": [{"provider": "codex", "label": "Codex"}],
            "can_switch": true
        },
        "usage": {
            "input_tokens": 1, "output_tokens": 2, "cached_input_tokens": 3,
            "context_window_tokens": null, "plan_label": "Max", "quota_windows": []
        },
        "usage_limits": [limit()]
    })
}

/// The same chat after the approval: the answer goes on and nothing waits any more.
pub(super) fn working() -> Value {
    let mut chat = waiting();
    if let Some(chat) = chat.as_object_mut() {
        for gone in [
            "scheduled_items",
            "connecting_prompt_id",
            "background_tasks",
        ] {
            chat.remove(gone);
        }
        chat.insert("pending_permission".into(), Value::Null);
        chat.insert("pending_plan".into(), Value::Null);
        chat.remove("rejection_reason_for");
        chat.remove("pending_setup");
        chat.insert("setup_answered".into(), json!("setup-1"));
        let sending =
            json!({"id": 7, "text": "Then the tests", "attachment_count": 1, "sending": true});
        chat.insert("queue_items".into(), json!([sending]));
        chat.insert(
            "messages".into(),
            json!([question(), answer("Here is the plan 👋", true)]),
        );
        if let Some(summary) = chat.get_mut("summary").and_then(Value::as_object_mut) {
            for gone in [
                "background_task_count",
                "background_wakeup",
                "usage_limit_continue_at_secs",
                "has_pending_setup",
            ] {
                summary.remove(gone);
            }
            summary.insert("run_state".into(), json!("working"));
            summary.insert("has_pending_permission".into(), json!(false));
            summary.insert("has_pending_plan".into(), json!(false));
        }
    }
    chat
}

/// The end of the turn.
pub(super) fn done() -> Value {
    let mut chat = working();
    if let Some(chat) = chat.as_object_mut() {
        chat.remove("queue_items");
        chat.insert("queued_prompts".into(), json!([]));
        let last = json!({
            "id": 3, "role": "System", "text": "Turn finished", "thinking": "", "tool_calls": [],
            "context_chips": [], "is_streaming": false
        });
        chat.insert(
            "messages".into(),
            json!([question(), answer("Here is the plan 👋.", false), last]),
        );
        if let Some(summary) = chat.get_mut("summary").and_then(Value::as_object_mut) {
            summary.insert("run_state".into(), json!("idle"));
            summary.insert("message_count".into(), json!(3));
        }
    }
    chat
}

/// Changes of the setup that wait for the user.
fn setup() -> Value {
    json!({
        "request_id": "setup-1",
        "reason": "Larger text in the terminal",
        "changes": [
            {"area": "Setting", "title": "terminal.font_size", "old": "13", "new": "15",
             "note": "Already set to this value.", "checked": true},
            {"area": "MCP server", "title": "docs", "new": "npx docs-server", "checked": false,
             "on_computer": true}
        ]
    })
}

fn question() -> Value {
    json!({
        "id": 1, "role": "User", "text": "Plan **coupons**", "thinking": "", "tool_calls": [],
        "context_chips": [
            {"label": "Image 1", "path": "", "line_range": null, "snippet": null,
             "image": {"mime_type": "image/png", "data": PNG}},
            {"label": "lib.rs:1-3", "path": "src/lib.rs", "line_range": [1, 3], "snippet": "mod cart;"}
        ],
        "is_streaming": false, "created_at_secs": 1_799_999_000
    })
}

fn answer(text: &str, is_streaming: bool) -> Value {
    json!({
        "id": 2, "role": "Assistant", "text": text, "thinking": "One per order.",
        "tool_calls": [
            {"call_id": "t-1", "name": "Read", "summary": "src/lib.rs", "output": "mod cart;",
             "status": "Completed", "touched_files": ["src/lib.rs"]},
            {"call_id": "t-2", "name": "Task", "summary": "Explore", "output": null, "status": "Running",
             "touched_files": [], "subagent": {"label": "Explore", "task": "Find the cart",
             "prompt": "Find it", "answer": "In src/cart", "state": "Completed"}},
            {"call_id": "t-3", "name": "Grep", "summary": "cart", "output": null, "status": "Failed",
             "touched_files": [], "parent_call_id": "t-2"}
        ],
        "context_chips": [], "plan": plan("accepted"), "is_streaming": is_streaming,
        "created_at_secs": 1_799_999_100, "provider": "claude"
    })
}

fn plan(decision: &str) -> Value {
    json!({
        "request_id": "plan-1", "tool_call_id": "t-9", "name": "Coupons", "overview": "One per order",
        "plan_markdown": "1. Add a type",
        "todos": [
            {"id": "a", "content": "Type", "status": "completed"},
            {"id": "b", "content": "Server", "status": "in_progress"}
        ],
        "phases": [{"name": "Later", "todos": [{"id": "c", "content": "Mail", "status": "pending"}]}],
        "decision": decision
    })
}

fn archived(folder: &Path) -> Result<ArchivedChatSnapshot> {
    let stored: StoredChat = read(json!({
        "id": "old-1", "provider": "codex", "profile_label": "Default", "title": "Old chat",
        "cwd": "/home/dev/shop", "archived": true, "updated_at_secs": 1_790_000_000,
        "messages": [question()],
        "usage": {
            "input_tokens": 0, "output_tokens": 0, "cached_input_tokens": 0,
            "context_window_tokens": null, "plan_label": null, "quota_windows": []
        }
    }))?;
    let project = Path::new("/home/dev/shop");
    ChatFiles::open(folder)?.save(project, &stored)?;
    let file = ChatFiles::file_of(folder, project, &stored.id);
    Ok(ArchivedChatSnapshot {
        summary: read(json!({
            "chat_id": "old-1", "workspace_id": "ws-1", "provider": "codex", "provider_label": "Codex",
            "profile_label": "Default", "title": "Old chat", "selected_model": null, "run_state": "idle",
            "has_pending_permission": false, "has_pending_plan": false, "archived": true,
            "message_count": 1, "updated_at_secs": 1_790_000_000, "last_error": null
        }))?,
        transcript: ArchivedChat::new(&stored, None, file),
    })
}

pub(super) fn pilot(state: &str) -> Value {
    let run = json!({
        "number": 42, "title": "Coupons", "url": "https://example.com/42", "phase": "Agent working",
        "step": "working", "slot": 1, "retry_at": 1_800_000_500, "provider": "Claude Code",
        "started_at": 1_799_990_000, "chat_id": "chat-1"
    });
    json!({
        "state": state, "state_label": "Working on 1 issue", "current": run, "runs": [run],
        "retry_at": 1_800_000_500,
        "queue": [{"number": 43, "title": "Mails", "url": "https://example.com/43", "waiting_on": [42],
                   "needs": "needs macOS"}],
        "results": [{"number": 41, "title": "Sorting", "kind": "merged", "label": "Merged",
                     "url": "https://example.com/41", "detail": "All good", "provider": "Codex",
                     "finished_at": 1_799_980_000}],
        "manual_tests": [{"heading": "#41 Sorting", "tested": false, "body": "Try it"}],
        "can_start": false, "start_blocker": "Sign in to GitHub first", "finished": 1,
        "queue_loading": true, "queue_loaded_at": 1_799_999_990, "error": "GitHub did not answer"
    })
}

pub(super) fn routine(id: &str, paused: bool) -> Value {
    json!({
        "id": id, "name": "Update dependencies", "schedule": "Every Monday at 08:00",
        "next_run_at": 1_800_100_000, "paused": paused,
        "last_run": {"result": "done", "label": "Done", "started_at": 1_799_900_000,
                     "finished_at": 1_799_900_100, "detail": "Nothing to do", "chat_id": "old-1",
                     "provider": "Codex", "scheduled": true},
        "chat_ids": ["old-1"]
    })
}

/// What the desktop answers a phone that manages routines.
pub(super) fn routine_answer(
    action: RoutineAction,
) -> std::result::Result<RoutineAnswer, RoutineError> {
    let id = match action {
        RoutineAction::NewForm => None,
        RoutineAction::EditForm { id } if id == "r-1" => Some(id),
        RoutineAction::EditForm { .. } => return Err(RoutineError::Gone),
        RoutineAction::Create(_) => {
            return Ok(RoutineAnswer::Saved {
                id: String::from("r-2"),
            });
        }
        RoutineAction::Edit { id, .. } => return Ok(RoutineAnswer::Saved { id }),
        _ => return Ok(RoutineAnswer::Done),
    };
    let form = read(json!({
        "id": id, "version": id.as_ref().map(|_| "v-1"), "name": "Update dependencies",
        "prompt": "Update what is safe",
        "schedule": {
            "repeat": "custom", "every": 2, "unit": "weeks", "weekdays": ["mon", "thu"],
            "time": "08:00", "start": "2027-01-04", "ends": {"after_runs": 10}
        },
        "provider": "claude", "profile_id": "work", "model": "opus",
        "thinking": {"option": "effort", "value": "high"}, "folder": "worktree", "catch_up": true,
        "today": "2027-01-15", "time_zone": "Europe/Berlin", "utc_offset_secs": 3600,
        "full_auto_confirmed": false
    }));
    form.map(|form| RoutineAnswer::Form(Box::new(form)))
        .map_err(|err| RoutineError::Invalid(err.to_string()))
}

pub(super) fn theme(id: &str, dark: bool) -> Result<HostThemeDto> {
    read(json!({
        "id": id, "name": id, "dark": dark, "background": "#101112", "surface": "#202122",
        "surface_elevated": "#303132", "surface_hover": "#404142", "border": "#505152", "text": "#F0F1F2",
        "text_muted": "#A0A1A2", "accent": "#3080F0", "accent_text": "#FFFFFF", "ok": "#20C060",
        "warn": "#F0A020", "danger": "#E04040"
    }))
}

fn limit() -> Value {
    json!({"label": "5h Window", "short_label": "5h", "used_percent": 61.5, "resets_at": 1_800_008_000})
}

pub(super) fn usage() -> Result<AccountUsageResponse> {
    read(json!({"accounts": [
        {"provider": "claude", "provider_label": "Claude Code", "account_label": "Work", "plan_label": "Max",
         "limits": [limit()], "age_secs": 120, "refreshing": true, "problem": null},
        {"provider": "codex", "provider_label": "Codex", "account_label": "Default", "plan_label": null,
         "limits": [], "age_secs": null, "refreshing": false, "problem": "not_signed_in"}
    ]}))
}

pub(super) fn models() -> Result<ProviderModelsDto> {
    let high = json!({"option": "effort", "value": "high", "label": "High"});
    read(json!({
        "provider": "claude", "models": [{"id": "opus", "label": "Opus", "thinking": [high]}],
        "default_thinking": [high], "preferred_model": "opus",
        "preferred_thinking": {"option": "effort", "value": "high"}, "error": "The list may be old"
    }))
}
