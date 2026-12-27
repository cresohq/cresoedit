//! A desktop for tests: one project whose chats the test changes, and the commands it got.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use creso_remote::{
    ChatDetailDto, LiveProjectChange, RemoteBridge, RemoteCommand, WorkspaceSnapshot,
};
use serde_json::{Value, json};
use tempfile::TempDir;

pub(crate) type Failure = Box<dyn std::error::Error>;

/// Project of [`Desk`].
pub(crate) const PROJECT: &str = "ws-1";

pub(crate) struct Desk {
    pub(crate) bridge: RemoteBridge,
    chats: Arc<Mutex<Vec<ChatDetailDto>>>,
    commands: Arc<Mutex<Vec<String>>>,
    _dir: TempDir,
}

impl Desk {
    /// Starts a desktop that answers like CresoEdit: it creates chats, takes messages, and
    /// refuses project changes.
    pub(crate) fn new() -> Result<Self, Failure> {
        let dir = tempfile::tempdir()?;
        let desk = Self {
            bridge: RemoteBridge::new(dir.path().join("devices.json"), true),
            chats: Arc::default(),
            commands: Arc::default(),
            _dir: dir,
        };
        desk.set_chats(Vec::new())?;
        let (bridge, chats) = (desk.bridge.clone(), Arc::clone(&desk.chats));
        let commands = Arc::clone(&desk.commands);
        thread::spawn(move || {
            while let Ok(command) = bridge.command_receiver().recv_blocking() {
                let done = run(command, &bridge, &chats);
                commands
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(done);
            }
        });
        Ok(desk)
    }

    pub(crate) fn set_chats(&self, chats: Vec<ChatDetailDto>) -> Result<(), Failure> {
        sync(&self.bridge, &chats)?;
        *self.chats.lock().unwrap_or_else(PoisonError::into_inner) = chats;
        Ok(())
    }

    /// What the desktop was told to do.
    pub(crate) fn commands(&self) -> Vec<String> {
        self.commands
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

fn run(command: RemoteCommand, bridge: &RemoteBridge, chats: &Mutex<Vec<ChatDetailDto>>) -> String {
    match command {
        RemoteCommand::CreateChat {
            provider,
            initial_prompt,
            model_id,
            ..
        } => {
            let text = initial_prompt.unwrap_or_default();
            let mut chats = chats.lock().unwrap_or_else(PoisonError::into_inner);
            let id = format!("new-{}", chats.len());
            if let Ok(chat) = chat(&id, "working", &[("User", &text)]) {
                chats.push(chat);
            }
            let _ = sync(bridge, &chats);
            let model = model_id.map_or_else(String::new, |model| format!(" with {model}"));
            format!("create {provider:?}{model}: {text}")
        }
        RemoteCommand::ListProviderModels {
            provider, reply, ..
        } => {
            let models = json!({
                "provider": provider, "default_thinking": [], "preferred_model": "gpt-5.6",
                "preferred_thinking": null,
                "models": [
                    {"id": "gpt-5.6", "label": "GPT-5.6", "thinking": []},
                    {"id": "gpt-5.6-mini", "label": "GPT-5.6 Mini", "thinking": []}
                ]
            });
            if let Ok(models) = serde_json::from_value(models) {
                reply.respond(models);
            }
            format!("models {provider:?}")
        }
        RemoteCommand::SendPrompt {
            chat_id,
            prompt,
            reply,
            ..
        } => {
            if let Some(reply) = reply {
                reply.respond(Ok(()));
            }
            format!("send {chat_id}: {prompt}")
        }
        RemoteCommand::LiveProject { change, reply } => {
            reply.respond(Err(String::from("Not allowed.")));
            match change {
                LiveProjectChange::Create { name } => format!("create project {name}"),
                LiveProjectChange::MakeAvailable { path } => format!("add {}", path.display()),
            }
        }
        RemoteCommand::RespondPermission {
            chat_id, option_id, ..
        } => format!("respond {chat_id}: {option_id}"),
        RemoteCommand::RespondPlan {
            chat_id, accepted, ..
        } => format!("plan {chat_id}: {accepted}"),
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
        providers: serde_json::from_value(json!([
            {"provider": "claude", "display_name": "Claude Code", "installed": true, "profiles": []},
            {"provider": "codex", "display_name": "Codex", "installed": true, "profiles": []},
            {"provider": "cursor", "display_name": "Cursor", "installed": false, "profiles": []}
        ]))?,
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
