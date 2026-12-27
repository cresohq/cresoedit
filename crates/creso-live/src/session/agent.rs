//! The agent of a call: a normal agent session whose only tools are the `live_*` ones.

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::thread;

use creso_agents::creso_mcp::live::LIVE_TOOLS;
use creso_agents::creso_mcp::model::CallerIdentity;
use creso_agents::creso_mcp::transport::{McpSocketServer, TokenStore};
use creso_agents::creso_mcp::{CRESOEDIT_MCP_SERVER_KEY, ToolAccess, build_launch_server};
use creso_agents::{
    AgentEvent, AgentHub, LocalSessionId, PermissionOptionKind, PermissionRequest, ProviderId,
    SessionLaunchSpec, oneshot_model_choice, trust_workspace,
};
use tracing::{debug, warn};

use super::{AgentInput, Input};
use crate::risk::option_of;
use crate::tools::Tools;

/// The agent as the call sees it.
pub(super) trait Agent: Send {
    fn prompt(&self, prompt: String);
    fn cancel(&self);
}

/// A session of an agent CLI. Dropping it ends the CLI and the tools.
pub(super) struct HubAgent {
    hub: Arc<std::sync::Mutex<AgentHub>>,
    session: LocalSessionId,
    _server: McpSocketServer,
}

impl HubAgent {
    /// Starts the agent, which reports to `inputs`.
    pub(super) fn start(
        mut spec: SessionLaunchSpec,
        brief: String,
        tools: Tools,
        inputs: &Sender<Input>,
    ) -> Result<Self, String> {
        let text = |err: std::io::Error| err.to_string();
        std::fs::create_dir_all(&spec.cwd).map_err(text)?;
        trust_own_folder(&spec);
        let tokens = Arc::new(TokenStore::new(true));
        let server = McpSocketServer::start_default(
            Arc::clone(&tokens),
            Arc::new(move |_, tool, arguments| tools.call(&tool, &arguments)),
        )
        .map_err(text)?;
        let token = tokens
            .register(CallerIdentity {
                chat_id: String::from("live"),
                project_root: spec.cwd.clone(),
                cwd: spec.cwd.clone(),
                access: ToolAccess::LIVE,
            })
            .map_err(text)?;
        let executable = std::env::current_exe().map_err(text)?;
        spec.mcp_servers = vec![build_launch_server(
            &executable,
            server.socket_path(),
            &token,
            ToolAccess::LIVE,
            0,
        )];
        spec.system_instructions = Some(brief);
        let (provider, model) = (spec.provider, spec.initial_model.clone());
        let mut hub = AgentHub::new();
        let events = hub.event_receiver();
        let session = hub.spawn_session(spec).map_err(|err| err.to_string())?;
        let hub = Arc::new(std::sync::Mutex::new(hub));
        let mut reader = Reader {
            hub: Arc::downgrade(&hub),
            session,
            provider,
            model,
            inputs: inputs.clone(),
            tools: HashSet::new(),
        };
        thread::Builder::new()
            .name(String::from("creso-live-agent"))
            .spawn(move || {
                while let Ok(event) = events.recv_blocking() {
                    if !reader.take(event) {
                        return;
                    }
                }
            })
            .map_err(text)?;
        Ok(Self {
            hub,
            session,
            _server: server,
        })
    }

    fn with_hub(&self, run: impl FnOnce(&AgentHub) -> Result<(), creso_agents::AgentError>) {
        let hub = self
            .hub
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Err(err) = run(&hub) {
            // An agent that is gone also reports its end as an event.
            warn!(%err, "The agent of a Live call did not take a command");
        }
    }
}

/// Cursor's CLI refuses folders the user did not trust. This one belongs to `CresoEdit`, so there
/// is nothing to ask. Starting the CLI for it takes a second: once is enough.
fn trust_own_folder(spec: &SessionLaunchSpec) {
    static TRUSTED: AtomicBool = AtomicBool::new(false);
    if spec.provider != ProviderId::Cursor || TRUSTED.load(Ordering::Relaxed) {
        return;
    }
    match trust_workspace(&spec.binary, &spec.cwd) {
        Ok(()) => TRUSTED.store(true, Ordering::Relaxed),
        // The CLI then says itself what is wrong.
        Err(err) => warn!(%err, "Could not trust the folder of Live calls for Cursor"),
    }
}

impl Agent for HubAgent {
    fn prompt(&self, prompt: String) {
        self.with_hub(|hub| hub.send_prompt(self.session, prompt, Vec::new()));
    }

    fn cancel(&self) {
        self.with_hub(|hub| hub.cancel_turn(self.session));
    }
}

/// Reads the events of the agent.
struct Reader {
    hub: std::sync::Weak<std::sync::Mutex<AgentHub>>,
    session: LocalSessionId,
    provider: ProviderId,
    /// The model the user chose for Live.
    model: Option<String>,
    inputs: Sender<Input>,
    /// The tool calls of the turn. Updates of one can arrive after the agent went on talking.
    tools: HashSet<String>,
}

impl Reader {
    /// Passes on `event`. Returns `false` when nobody listens any more.
    fn take(&mut self, event: AgentEvent) -> bool {
        let input = match event {
            AgentEvent::Connected {
                models,
                config_options,
                ..
            } => {
                // A call needs quick answers, so without a choice it takes a small model.
                let model = oneshot_model_choice(self.provider, self.model.as_deref(), &models);
                let current = config_options
                    .iter()
                    .find(|option| option.is_model_option())
                    .map(|option| &option.current_value);
                if let Some(model) = model.filter(|model| Some(model) != current) {
                    self.with_hub(|hub| {
                        hub.set_config_option(self.session, String::from("model"), model)
                    });
                }
                AgentInput::Ready
            }
            AgentEvent::TextDelta { delta, .. } => AgentInput::Text(delta),
            AgentEvent::ToolCallUpdated { tool_call, .. }
                if self.tools.insert(tool_call.call_id.clone()) =>
            {
                AgentInput::Tool
            }
            AgentEvent::ToolCallUpdated { .. } | AgentEvent::ThinkingDelta { .. } => {
                AgentInput::Alive
            }
            AgentEvent::PermissionRequested { request, .. } => {
                let answer = answer_own_request(self.provider, &request);
                debug!(title = %request.title, answer, "Live agent asked for permission");
                self.with_hub(|hub| {
                    hub.respond_permission(self.session, request.request_id, answer)
                });
                return true;
            }
            AgentEvent::PlanRequested { plan, .. } => {
                let reason = Some(String::from("There is nothing to plan in a call."));
                self.with_hub(|hub| hub.respond_plan(self.session, plan.request_id, false, reason));
                return true;
            }
            AgentEvent::TurnCompleted { .. } => {
                self.tools.clear();
                AgentInput::Done
            }
            AgentEvent::Error { message, .. } => AgentInput::Failed(message),
            AgentEvent::Exited { .. } => AgentInput::Gone(String::from("The agent stopped.")),
            _ => return true,
        };
        self.inputs.send(Input::Agent(input)).is_ok()
    }

    fn with_hub(&self, run: impl FnOnce(&AgentHub) -> Result<(), creso_agents::AgentError>) {
        let Some(hub) = self.hub.upgrade() else {
            return;
        };
        let hub = hub
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Err(err) = run(&hub) {
            warn!(%err, "The agent of a Live call did not take a command");
        }
    }
}

/// The agent of a call may use the tools of CresoEdit and nothing else. An empty answer rejects.
fn answer_own_request(provider: ProviderId, request: &PermissionRequest) -> String {
    let own_tool = request.is_builtin_cresoedit_mcp()
        || (provider == ProviderId::Cursor && is_cursor_title_of_own_tool(request));
    let kind = if own_tool {
        PermissionOptionKind::AllowOnce
    } else {
        PermissionOptionKind::RejectOnce
    };
    option_of(request, kind)
        .or_else(|| {
            let always = PermissionOptionKind::AllowAlways;
            (kind == PermissionOptionKind::AllowOnce)
                .then(|| option_of(request, always))
                .flatten()
        })
        .unwrap_or_default()
        .to_owned()
}

/// Cursor names an MCP tool nowhere but in the title, as `<server>-<tool>: <tool>`. Commands and
/// files have their own kinds of requests there.
fn is_cursor_title_of_own_tool(request: &PermissionRequest) -> bool {
    request.tool_name.as_deref() == Some("other")
        && request.command.is_none()
        && request.file_path.is_none()
        && LIVE_TOOLS
            .iter()
            .any(|tool| request.title == format!("{CRESOEDIT_MCP_SERVER_KEY}-{tool}: {tool}"))
}

#[cfg(test)]
mod tests {
    use creso_agents::PermissionRequest;
    use serde_json::json;

    use super::{ProviderId, answer_own_request};

    #[test]
    fn the_agent_of_a_call_may_only_use_its_tools() -> Result<(), serde_json::Error> {
        let answer = |provider, title: &str, kind: &str, more: serde_json::Value| {
            let mut request = json!({
                "request_id": "1", "title": title, "detail": "", "tool_name": kind,
                "command": null, "file_path": null, "mcp_server": null,
                "options": [
                    {"option_id": "yes", "label": "Allow", "kind": "AllowOnce"},
                    {"option_id": "no", "label": "Reject", "kind": "RejectOnce"}
                ]
            });
            if let (Some(request), Some(more)) = (request.as_object_mut(), more.as_object()) {
                request.extend(more.clone());
            }
            serde_json::from_value::<PermissionRequest>(request)
                .map(|request| answer_own_request(provider, &request))
        };
        let (claude, cursor) = (ProviderId::Claude, ProviderId::Cursor);
        let tool = "live_list_projects";
        let own = json!({ "mcp_server": "cresoedit" });
        assert_eq!(answer(claude, tool, tool, own)?, "yes");
        // The name of a tool alone proves nothing.
        assert_eq!(answer(claude, tool, tool, json!({}))?, "no");
        let other = json!({ "mcp_server": "other" });
        assert_eq!(answer(claude, tool, tool, other)?, "no");
        let command = json!({ "mcp_server": "cresoedit", "command": "ls" });
        assert_eq!(answer(claude, tool, tool, command)?, "no");

        let title = "cresoedit-live_list_projects: live_list_projects";
        assert_eq!(answer(cursor, title, "other", json!({}))?, "yes");
        assert_eq!(answer(claude, title, "other", json!({}))?, "no");
        assert_eq!(answer(cursor, title, "execute", json!({}))?, "no");
        let command = json!({ "command": "ls" });
        assert_eq!(answer(cursor, title, "other", command)?, "no");
        let title = "cresoedit-live_delete_all: live_delete_all";
        assert_eq!(answer(cursor, title, "other", json!({}))?, "no");
        Ok(())
    }
}
