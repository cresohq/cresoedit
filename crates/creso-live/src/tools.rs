//! What the agent of a call can do, by its `live_*` tools. They run on the threads of the MCP
//! server and work on the same data and commands as the phone app itself.

mod models;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use creso_agents::creso_mcp::live::{
    LIVE_WAIT_SECS, TOOL_ASK_REQUEST, TOOL_CREATE_PROJECT, TOOL_LIST_CHATS, TOOL_LIST_MODELS,
    TOOL_LIST_PROJECTS, TOOL_MAKE_AVAILABLE, TOOL_READ_CHAT, TOOL_SEND_MESSAGE, TOOL_START_CHAT,
};
use creso_agents::creso_mcp::protocol::ToolCallOutcome;
use creso_agents::{ChatMessageRole, ProviderId};
use creso_projects::ProjectStore;
use creso_remote::{
    ChatDetailDto, ChatSummaryDto, LiveProjectChange, LiveProjectReply, LiveRequest, RemoteBridge,
    RemoteCommand, RemoteRunState, SendPromptReply, WorkspaceChatsResponse,
};
use serde_json::{Value, json};

use crate::watch::{Watch, shorten, waiting_request};

/// Longest wait for the desktop, with room for the answer within the tool's own time limit.
const DESKTOP_WAIT: Duration = Duration::from_secs(LIVE_WAIT_SECS - 5);
const POLL: Duration = Duration::from_millis(50);
/// Messages of a chat the agent reads at once, and characters of each.
const MESSAGES_READ: usize = 8;
const MESSAGE_CHARS: usize = 1500;

/// A project that is only saved in CresoEdit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SavedProject {
    pub(crate) name: String,
    pub(crate) path: PathBuf,
}

/// The projects saved in CresoEdit on this computer.
pub(crate) fn saved_projects() -> Vec<SavedProject> {
    ProjectStore::load_default_or_empty()
        .sorted_projects()
        .into_iter()
        .filter(|project| !project.is_remote())
        .map(|project| SavedProject {
            name: project.name.clone(),
            path: project.root_path.clone(),
        })
        .collect()
}

type Ask = Box<dyn Fn(LiveRequest) + Send + Sync>;
type Outcome = Result<Value, String>;

/// Runs the tools.
pub(crate) struct Tools {
    bridge: RemoteBridge,
    watch: Arc<Mutex<Watch>>,
    saved: fn() -> Vec<SavedProject>,
    /// Has the call ask the user about a request.
    ask: Ask,
}

impl Tools {
    pub(crate) fn new(
        bridge: RemoteBridge,
        watch: Arc<Mutex<Watch>>,
        saved: fn() -> Vec<SavedProject>,
        ask: Ask,
    ) -> Self {
        Self {
            bridge,
            watch,
            saved,
            ask,
        }
    }

    /// Runs `tool`. Blocks while the desktop works on it.
    pub(crate) fn call(&self, tool: &str, arguments: &Value) -> ToolCallOutcome {
        let text = |name: &str| {
            let text = arguments
                .get(name)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim();
            if text.is_empty() {
                Err(format!("`{name}` is missing."))
            } else {
                Ok(text.to_owned())
            }
        };
        let named = |name: &str| arguments.get(name).and_then(Value::as_str);
        let run = || match tool {
            TOOL_LIST_PROJECTS => Ok(self.list_projects()),
            TOOL_LIST_CHATS => self.list_chats(&text("project_id")?),
            TOOL_READ_CHAT => self.read_chat(&text("project_id")?, &text("chat_id")?),
            TOOL_LIST_MODELS => self.list_models(&text("project_id")?, &text("agent")?),
            TOOL_START_CHAT => self.start_chat(
                &text("project_id")?,
                &text("message")?,
                named("agent"),
                named("model"),
            ),
            TOOL_SEND_MESSAGE => {
                self.send_message(&text("project_id")?, &text("chat_id")?, &text("message")?)
            }
            TOOL_ASK_REQUEST => self.ask_request(&text("project_id")?, &text("chat_id")?),
            TOOL_MAKE_AVAILABLE => self.change_project(LiveProjectChange::MakeAvailable {
                path: PathBuf::from(text("path")?),
            }),
            TOOL_CREATE_PROJECT => self.change_project(LiveProjectChange::Create {
                name: text("name")?,
            }),
            _ => Err(format!("Unknown tool `{tool}`.")),
        };
        match run() {
            Ok(value) => ToolCallOutcome::Ok(value.to_string()),
            Err(reason) => ToolCallOutcome::Err(reason),
        }
    }

    fn watch(&self) -> MutexGuard<'_, Watch> {
        self.watch.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn list_projects(&self) -> Value {
        let available = self.bridge.list_workspaces();
        let saved: Vec<Value> = (self.saved)()
            .into_iter()
            .filter(|saved| available.iter().all(|ws| Path::new(&ws.path) != saved.path))
            .map(|saved| json!({ "name": saved.name, "path": saved.path }))
            .collect();
        let available: Vec<Value> = available
            .into_iter()
            .map(|ws| {
                json!({
                    "project_id": ws.id,
                    "name": ws.name,
                    "open_on_computer": ws.window_open,
                    "always_available": ws.pinned,
                    "git_branch": ws.git_branch,
                    "uncommitted_files": ws.git_dirty_count,
                    "chats": ws.active_chat_count,
                    "chats_working": ws.working_count,
                    "chats_waiting_for_user": ws.approval_count,
                    "chats_failed": ws.error_count,
                })
            })
            .collect();
        json!({ "projects": available, "only_saved": saved })
    }

    fn project(&self, id: &str) -> Result<WorkspaceChatsResponse, String> {
        self.bridge
            .workspace_chats(id)
            .ok_or_else(|| String::from("Unknown project_id. Call live_list_projects first."))
    }

    fn chat(&self, project: &str, chat: &str) -> Result<ChatDetailDto, String> {
        self.bridge
            .active_chat_detail(project, chat)
            .ok_or_else(|| String::from("Unknown chat_id. Call live_list_chats first."))
    }

    fn list_chats(&self, project: &str) -> Outcome {
        let project = self.project(project)?;
        let agents: Vec<Value> = project
            .providers
            .iter()
            .filter(|agent| agent.installed)
            .map(|agent| json!({ "agent": agent.provider.as_str(), "name": agent.display_name }))
            .collect();
        let chats: Vec<Value> = project.active.iter().map(summary).collect();
        Ok(json!({ "project": project.workspace.name, "chats": chats, "agents": agents }))
    }

    fn read_chat(&self, project: &str, chat_id: &str) -> Outcome {
        let chat = self.chat(project, chat_id)?;
        let mut messages: Vec<Value> = chat
            .messages
            .iter()
            .rev()
            .filter(|message| {
                message.role != ChatMessageRole::System && !message.text.trim().is_empty()
            })
            .take(MESSAGES_READ)
            .map(|message| {
                json!({
                    "from": if message.role == ChatMessageRole::User { "user" } else { "agent" },
                    "text": shorten(message.text.trim(), MESSAGE_CHARS),
                })
            })
            .collect();
        messages.reverse();
        let request = waiting_request(&self.bridge, project, chat_id);
        Ok(json!({
            "chat": summary(&chat.summary),
            "waiting_request": request.map(|request| json!({
                "what": request.title,
                "detail": shorten(&request.detail, MESSAGE_CHARS),
            })),
            "messages_waiting_to_be_sent": chat.queued_prompts.len(),
            "last_messages": messages,
        }))
    }

    fn start_chat(
        &self,
        project_id: &str,
        message: &str,
        agent: Option<&str>,
        model: Option<&str>,
    ) -> Outcome {
        let started = Instant::now();
        let project = self.project(project_id)?;
        let provider = choose_agent(&project, agent)?;
        let model = model
            .map(str::trim)
            .filter(|model| !model.is_empty())
            .map(|model| self.choose_model(project_id, provider, model))
            .transpose()?;
        self.send(RemoteCommand::CreateChat {
            workspace_id: project_id.to_owned(),
            provider,
            profile_id: None,
            model_id: model.as_ref().map(|model| model.id.clone()),
            initial_prompt: Some(message.to_owned()),
            thinking: None,
        })?;
        // The desktop does not name the new chat, so it is recognized by its first message.
        let is_new = |chat: &ChatSummaryDto| {
            chat.provider == provider && project.active.iter().all(|c| c.chat_id != chat.chat_id)
        };
        let has_message = |chat: &ChatSummaryDto| {
            self.bridge
                .active_chat_detail(project_id, &chat.chat_id)
                .is_some_and(|chat| {
                    let sent = chat.messages.iter().map(|sent| sent.text.as_str());
                    let queued = chat.queued_prompts.iter().map(String::as_str);
                    sent.chain(queued).any(|text| text.trim() == message)
                })
        };
        // The models may have taken a part of the time.
        let chat = wait_at_most(DESKTOP_WAIT.saturating_sub(started.elapsed()), || {
            let chats = self.bridge.workspace_chats(project_id)?.active;
            chats
                .into_iter()
                .find(|chat| is_new(chat) && has_message(chat))
        })
        .ok_or("CresoEdit did not start the chat. The agent may not work on this computer.")?;
        self.watch().expect(project_id, &chat.chat_id, None);
        Ok(json!({
            "started": true,
            "chat_id": chat.chat_id,
            "agent": chat.provider_label,
            "model": model.map(|model| model.label),
            "note": "CresoEdit tells you when it is done.",
        }))
    }

    fn send_message(&self, project: &str, chat_id: &str, message: &str) -> Outcome {
        let chat = self.chat(project, chat_id)?;
        // The desktop drops a waiting plan when a message arrives. That needs the user's no.
        if chat.pending_plan.is_some() {
            return Err(String::from(
                "The chat waits for the user to accept or reject its plan. Use live_ask_request.",
            ));
        }
        let (reply, answer) = SendPromptReply::new();
        let earlier = self.watch().expect(project, chat_id, Some(&chat));
        let sent = self
            .send(RemoteCommand::SendPrompt {
                workspace_id: project.to_owned(),
                chat_id: chat_id.to_owned(),
                prompt: message.to_owned(),
                images: Vec::new(),
                reply: Some(reply),
            })
            .and_then(|()| match wait_for(|| answer.try_recv().ok()) {
                Some(Ok(())) => Ok(()),
                Some(Err(err)) => Err(err.message()),
                None => Err(String::from("CresoEdit did not answer.")),
            });
        if let Err(reason) = sent {
            self.watch().take_back(project, chat_id, earlier);
            return Err(reason);
        }
        let queued = matches!(
            chat.summary.run_state,
            RemoteRunState::Working | RemoteRunState::WaitingForApproval
        );
        Ok(json!({
            "sent": true,
            "waits_for_the_running_turn": queued,
            "note": "CresoEdit tells you when it is done.",
        }))
    }

    fn ask_request(&self, project: &str, chat: &str) -> Outcome {
        let request = self.watch().request(&self.bridge, project, chat);
        let Some(request) = request else {
            return Err(String::from("This chat does not wait for the user."));
        };
        (self.ask)(request);
        Ok(json!({
            "note": "CresoEdit asks the user itself as soon as you end your turn. Say nothing more.",
        }))
    }

    fn change_project(&self, change: LiveProjectChange) -> Outcome {
        let (reply, answer) = LiveProjectReply::new();
        self.send(RemoteCommand::LiveProject { change, reply })?;
        let id = wait_for(|| answer.try_recv().ok())
            .unwrap_or_else(|| Err(String::from("CresoEdit did not answer.")))?;
        // The project shows up in the lists a moment after the desktop made the change.
        let project = wait_for(|| self.bridge.workspace_chats(&id));
        Ok(json!({
            "done": true,
            "project_id": id,
            "name": project.map(|project| project.workspace.name),
        }))
    }

    fn send(&self, command: RemoteCommand) -> Result<(), String> {
        self.bridge.send_command(command)
    }
}

/// Waits until `ready` has a result, but not longer than [`DESKTOP_WAIT`].
fn wait_for<T>(ready: impl FnMut() -> Option<T>) -> Option<T> {
    wait_at_most(DESKTOP_WAIT, ready)
}

/// Waits until `ready` has a result, but not longer than `limit`.
fn wait_at_most<T>(limit: Duration, mut ready: impl FnMut() -> Option<T>) -> Option<T> {
    let started = Instant::now();
    loop {
        let result = ready();
        if result.is_some() || started.elapsed() > limit {
            return result;
        }
        thread::sleep(POLL);
    }
}

/// The agent the user named, or else the one the project's newest chat uses.
fn choose_agent(
    project: &WorkspaceChatsResponse,
    wanted: Option<&str>,
) -> Result<ProviderId, String> {
    let installed: Vec<_> = project.providers.iter().filter(|p| p.installed).collect();
    let names = || {
        let names: Vec<&str> = installed.iter().map(|p| p.provider.as_str()).collect();
        names.join(", ")
    };
    let wanted = wanted.unwrap_or_default().trim().to_lowercase();
    if !wanted.is_empty() {
        return installed
            .iter()
            .find(|p| {
                let name = p.display_name.to_lowercase();
                p.provider.as_str() == wanted || name.contains(&wanted) || wanted.contains(&name)
            })
            .map(|p| p.provider)
            .ok_or_else(|| format!("This agent is not installed. Installed: {}.", names()));
    }
    let newest = project
        .active
        .iter()
        .chain(&project.archived)
        .filter(|chat| installed.iter().any(|p| p.provider == chat.provider))
        .max_by_key(|chat| chat.updated_at_secs)
        .map(|chat| chat.provider);
    newest
        .or_else(|| installed.first().map(|p| p.provider))
        .ok_or_else(|| String::from("No agent is installed on this computer."))
}

fn summary(chat: &ChatSummaryDto) -> Value {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |now| now.as_secs());
    let waits_for = if chat.has_pending_permission {
        Some("permission")
    } else if chat.has_pending_plan {
        Some("plan")
    } else {
        None
    };
    json!({
        "chat_id": chat.chat_id,
        "title": chat.title,
        "agent": chat.provider_label,
        "model": chat.selected_model,
        "state": chat.run_state,
        "waits_for_user": waits_for,
        "error": chat.last_error,
        "background_tasks": chat.background_task_count,
        "last_activity_minutes_ago": now.saturating_sub(chat.updated_at_secs) / 60,
    })
}
