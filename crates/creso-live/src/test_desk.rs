//! A desktop for tests: one project whose chats the test changes, and the commands it got.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use creso_remote::{
    ChatDetailDto, RemoteBridge, RemoteCommand, SendPromptError, WorkspaceSnapshot,
};
use serde_json::{Value, json};
use tempfile::TempDir;

pub(crate) type Failure = Box<dyn std::error::Error>;

/// Project of [`Desk`].
pub(crate) const PROJECT: &str = "ws-1";

pub(crate) struct Desk {
    pub(crate) bridge: RemoteBridge,
    commands: Arc<Mutex<Vec<String>>>,
    _dir: TempDir,
}

impl Desk {
    /// Starts a desktop that takes messages, but whose chats change only with
    /// [`Self::set_chats`].
    pub(crate) fn new() -> Result<Self, Failure> {
        let dir = tempfile::tempdir()?;
        let desk = Self {
            bridge: RemoteBridge::new(dir.path().join("devices.json"), true),
            commands: Arc::default(),
            _dir: dir,
        };
        desk.set_chats(&[])?;
        let commands_in = desk.bridge.command_receiver();
        let commands = Arc::clone(&desk.commands);
        thread::spawn(move || {
            while let Ok(command) = commands_in.recv_blocking() {
                let done = run(command);
                commands
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(done);
            }
        });
        Ok(desk)
    }

    pub(crate) fn set_chats(&self, chats: &[ChatDetailDto]) -> Result<(), Failure> {
        sync(&self.bridge, chats)
    }

    /// What the desktop was told to do.
    pub(crate) fn commands(&self) -> Vec<String> {
        self.commands
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

fn run(command: RemoteCommand) -> String {
    match command {
        RemoteCommand::SendPrompt {
            chat_id,
            prompt,
            reply,
            ..
        } => {
            let refused = prompt == "refuse this";
            if let Some(reply) = reply {
                reply.respond(if refused {
                    Err(SendPromptError::Missing)
                } else {
                    Ok(())
                });
            }
            format!("send {chat_id}: {prompt}")
        }
        RemoteCommand::CancelTurn { chat_id, .. } => format!("cancel {chat_id}"),
        RemoteCommand::RespondPermission {
            chat_id,
            option_id,
            request_id,
            reply,
            ..
        } => {
            if let Some(reply) = reply {
                reply.respond(if request_id == "expired" {
                    Err(String::from("Too late"))
                } else {
                    Ok(())
                });
            }
            format!("respond {chat_id}: {option_id}")
        }
        RemoteCommand::RespondPlan {
            chat_id,
            accepted,
            reply,
            ..
        } => {
            if let Some(reply) = reply {
                reply.respond(Ok(()));
            }
            format!("plan {chat_id}: {accepted}")
        }
        other => format!("{other:?}"),
    }
}

fn sync(bridge: &RemoteBridge, chats: &[ChatDetailDto]) -> Result<(), Failure> {
    let waiting = chats
        .iter()
        .filter(|c| c.pending_permission.is_some() || c.pending_plan.is_some())
        .count();
    let snapshot = WorkspaceSnapshot {
        overview: Some(serde_json::from_value(json!({
            "id": PROJECT, "name": "Shop", "path": "/home/dev/shop",
            "active_chat_count": chats.len(), "archived_chat_count": 0, "working_count": 0,
            "approval_count": waiting, "error_count": 0, "git_branch": "main",
            "git_dirty_count": 0, "window_open": true, "pinned": false
        }))?),
        root_path: PathBuf::from("/home/dev/shop"),
        active_chats: chats.to_vec(),
        ..WorkspaceSnapshot::default()
    };
    bridge.sync_workspaces(BTreeMap::from([(PROJECT.to_owned(), snapshot)]));
    Ok(())
}

/// A chat of Codex with these messages, each a role and its text.
pub(crate) fn chat(
    id: &str,
    state: &str,
    messages: &[(&str, &str)],
) -> Result<ChatDetailDto, Failure> {
    let messages: Vec<Value> = messages
        .iter()
        .zip(1_u64..)
        .map(|((role, text), id)| {
            json!({
                "id": id, "role": role, "text": text, "thinking": "", "tool_calls": [],
                "context_chips": [], "is_streaming": false
            })
        })
        .collect();
    Ok(serde_json::from_value(json!({
        "summary": {
            "chat_id": id, "workspace_id": PROJECT, "provider": "codex",
            "provider_label": "Codex", "profile_label": "Default", "title": format!("Chat {id}"),
            "selected_model": null, "run_state": state, "has_pending_permission": false,
            "has_pending_plan": false, "archived": false, "message_count": messages.len(),
            "updated_at_secs": 1, "last_error": null
        },
        "messages": messages, "models": [], "config_options": [], "pending_permission": null,
        "pending_plan": null, "queued_prompts": [],
        "usage": {
            "input_tokens": 0, "output_tokens": 0, "cached_input_tokens": 0,
            "context_window_tokens": null, "plan_label": null, "quota_windows": []
        }
    }))?)
}

/// The same chat waiting for permission to run `command`.
pub(crate) fn asks(mut chat: ChatDetailDto, command: &str) -> Result<ChatDetailDto, Failure> {
    chat.summary.has_pending_permission = true;
    chat.pending_permission = Some(serde_json::from_value(json!({
        "request_id": "7", "title": "Run command", "detail": "", "tool_name": "execute",
        "command": command, "file_path": null,
        "options": [
            {"option_id": "yes", "label": "Allow", "kind": "AllowOnce"},
            {"option_id": "no", "label": "Reject", "kind": "RejectOnce"}
        ]
    }))?);
    Ok(chat)
}

/// The same chat, whose newest message used these tools.
pub(crate) fn uses(mut chat: ChatDetailDto, tools: &[&str]) -> Result<ChatDetailDto, Failure> {
    let last = chat.messages.last_mut().ok_or("no message")?;
    Arc::make_mut(last).tool_calls = tools
        .iter()
        .zip(1..)
        .map(|(name, id)| {
            serde_json::from_value(json!({
                "call_id": format!("{id}"), "name": name, "summary": "", "output": null,
                "status": "Running", "touched_files": []
            }))
        })
        .collect::<Result<_, _>>()?;
    Ok(chat)
}
