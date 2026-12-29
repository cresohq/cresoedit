//! The built-in MCP server, which gives agents tools of CresoEdit: it runs as long as the chat
//! manager does, with or without an editor.
//!
//! Unused means free: while the settings turn every group of tools off, there is no socket and no
//! thread. Socket workers wait for the answers; the logic never waits for them. What agents know
//! about each other and delegate is answered here, everything else by the editor of the project.

use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use async_channel::{Receiver, Sender};
use creso_agents::creso_mcp::delegation::{
    DELEGATION_TOOLS, DelegationRequest, TOOL_LIST_DELEGATION_TARGETS,
};
use creso_agents::creso_mcp::model::{CallerIdentity, filter_and_format_agents};
use creso_agents::creso_mcp::protocol::ToolCallOutcome;
use creso_agents::creso_mcp::setup::TOOL_PROPOSE_CHANGES;
use creso_agents::creso_mcp::transport::{
    McpSocketServer, SOCKET_IO_TIMEOUT, TokenStore, ToolHandler,
};
use creso_agents::creso_mcp::{
    CRESOEDIT_MCP_SERVER_KEY, DELEGATE_TIMEOUT_MARGIN_SECS, PROPOSAL_WAIT_SECS,
    TOOL_LIST_ACTIVE_AGENTS, ToolAccess, build_launch_server, docs,
};
use creso_agents::{SessionAccess, SessionLaunchSpec};
use creso_chats_client::protocol::{EditorAnswer, Question};
use creso_core::agent_delegation::TIMEOUT_MINUTES_STEPS;
use creso_core::clock::unix_secs;
use serde_json::Value;
use tracing::{info, warn};

use crate::agent_registry::AgentRegistry;
use crate::context::{Cx, Reads, Task};
use crate::editors::ReadEditors;

const NO_EDITOR: &str = "CresoEdit is not open, so there is no editor to ask. The chats go on \
    without it. Do not wait for it: go on without this tool, or ask the user to open CresoEdit.";
const OFF: &str = "CresoEdit's read-only tools are turned off in Settings.";
const ENDS: &str = "CresoEdit MCP server is disabled or shutting down.";

/// The MCP server of the chat manager. Nowhere else does it exist.
#[derive(Debug, Default)]
pub struct Tools {
    server: Option<Server>,
    /// Where the socket is, when not in the usual folder.
    #[cfg(test)]
    folder: Option<PathBuf>,
}

/// Dropping it first ends the answers, and then the socket.
#[derive(Debug)]
struct Server {
    _answers: Task<()>,
    executable: PathBuf,
    tokens: Arc<TokenStore>,
    socket: McpSocketServer,
}

/// A tool an agent calls. A socket worker waits for the answer.
struct Call {
    caller: CallerIdentity,
    tool: String,
    arguments: Value,
    reply: mpsc::SyncSender<ToolCallOutcome>,
}

impl Call {
    fn answer(self, outcome: ToolCallOutcome) {
        // The agent may be gone meanwhile.
        let _ = self.reply.try_send(outcome);
    }

    fn refuse(self, why: &str) {
        self.answer(ToolCallOutcome::Err(why.to_owned()));
    }
}

impl Tools {
    /// Prepares the server of the chat manager. It starts once an editor told the settings.
    pub(crate) fn init(cx: &mut Cx<'_>) {
        cx.set_global(Self::default());
    }

    /// Follows the settings: the server runs while any group is on.
    pub(crate) fn follow_editors(cx: &mut Cx<'_>) {
        if !cx.has_global::<Self>() {
            return;
        }
        let wanted = cx
            .settings()
            .is_some_and(|settings| !settings.tools.is_empty());
        let before = &mut cx.global_mut::<Self>().server;
        if wanted == before.is_some() {
            return;
        }
        if let Some(before) = before.take() {
            let Server {
                _answers: answers,
                tokens,
                socket,
                ..
            } = before;
            drop(answers);
            tokens.disable_and_clear();
            // Waits for the thread of the socket.
            let stop = cx.background_executor().spawn(async move { drop(socket) });
            stop.detach();
            info!("Stopped CresoEdit MCP server");
            return;
        }
        match Self::start(cx) {
            Ok(server) => {
                info!(socket = %server.socket.socket_path().display(), "Started CresoEdit MCP server");
                cx.global_mut::<Self>().server = Some(server);
            }
            // The next change of the settings tries again.
            Err(err) => warn!(%err, "Could not start CresoEdit MCP server"),
        }
    }

    /// Binds a socket, which does not take long: the agents that start next need it.
    fn start(cx: &Cx<'_>) -> std::io::Result<Server> {
        let (ask, asked) = async_channel::bounded(64);
        let tokens = Arc::new(TokenStore::new(true));
        let handler: ToolHandler =
            Arc::new(move |caller, tool, arguments| wait_for(&ask, caller, tool, arguments));
        let known = Arc::clone(&tokens);
        #[cfg(test)]
        let socket = match &cx.global::<Self>().folder {
            Some(folder) => start_in(folder, known, handler),
            None => McpSocketServer::start_default(known, handler),
        }?;
        #[cfg(not(test))]
        let socket = McpSocketServer::start_default(known, handler)?;
        Ok(Server {
            _answers: answers(asked, cx),
            executable: creso_manager::own_program()?,
            tokens,
            socket,
        })
    }

    /// Whether chats get the tools that only read.
    pub(crate) fn inspects<H: ReadEditors + ?Sized>(cx: &H) -> bool {
        Reads::<Self>::try_state(cx).is_some_and(|tools| tools.server.is_some())
            && cx.settings().is_some_and(|settings| settings.tools.inspect)
    }

    /// Ends the server, so that no agent hears from a program that is about to end.
    pub(crate) fn finish(cx: &mut Cx<'_>) {
        if cx.has_global::<Self>() {
            drop(cx.global_mut::<Self>().server.take());
        }
    }

    /// The agent of a chat is gone, and its access with it.
    pub(crate) fn revoke_chat(project: &Path, chat_id: &str, cx: &Cx<'_>) {
        let tools = Reads::<Self>::try_state(cx);
        if let Some(server) = tools.and_then(|tools| tools.server.as_ref()) {
            server.tokens.revoke_chat(project, chat_id);
        }
    }

    /// Adds the server to `spec` and returns the tools the chat gets.
    pub(crate) fn attach(
        spec: &mut SessionLaunchSpec,
        project: &Path,
        run_cwd: &Path,
        chat_id: &str,
        delegates: bool,
        cx: &Cx<'_>,
    ) -> ToolAccess {
        if spec.oneshot_text || creso_ssh::is_remote(project) || creso_ssh::is_remote(run_cwd) {
            return ToolAccess::default();
        }
        let server = Reads::<Self>::try_state(cx).and_then(|tools| tools.server.as_ref());
        let Some((server, settings)) = server.zip(cx.settings()) else {
            return ToolAccess::default();
        };
        let on = settings.tools;
        // Unattended runs (Pilot, routines) have nobody watching for a dialog.
        let propose = on.propose && spec.access == SessionAccess::Interactive;
        let access = ToolAccess {
            inspect: on.inspect,
            delegate: on.delegate && delegates,
            propose,
            propose_mcp: propose && on.propose_mcp,
            live: false,
        };
        if access.is_empty() {
            return access;
        }
        let token = server.tokens.register(CallerIdentity {
            chat_id: chat_id.to_owned(),
            project_root: project.to_path_buf(),
            cwd: run_cwd.to_path_buf(),
            access,
        });
        let token = match token {
            Ok(token) => token,
            Err(err) => {
                warn!(%err, "Could not generate a token for the CresoEdit MCP server");
                return ToolAccess::default();
            }
        };
        spec.mcp_servers
            .retain(|server| server.key != CRESOEDIT_MCP_SERVER_KEY);
        spec.mcp_servers.push(build_launch_server(
            &server.executable,
            server.socket.socket_path(),
            &token,
            access,
            delegate_timeout_secs(),
        ));
        access
    }
}

#[cfg(all(test, unix))]
fn start_in(
    folder: &Path,
    tokens: Arc<TokenStore>,
    handler: ToolHandler,
) -> std::io::Result<McpSocketServer> {
    McpSocketServer::start_in(folder, tokens, handler)
}

#[cfg(all(test, not(unix)))]
fn start_in(
    _: &Path,
    tokens: Arc<TokenStore>,
    handler: ToolHandler,
) -> std::io::Result<McpSocketServer> {
    McpSocketServer::start_default(tokens, handler)
}

/// How long the MCP bridge (and Codex) of a new session waits for one delegated run: the
/// longest time limit the settings offer. A limit raised later then needs no new session;
/// CresoEdit's own timer ends each run at the limit set when it started.
fn delegate_timeout_secs() -> u64 {
    let minutes = TIMEOUT_MINUTES_STEPS.iter().copied().max().unwrap_or(60);
    u64::from(minutes).saturating_mul(60)
}

/// How long an agent waits for the answer of `tool`.
fn longest_wait(tool: &str) -> Duration {
    if DELEGATION_TOOLS.contains(&tool) {
        let limit = delegate_timeout_secs();
        Duration::from_secs(limit.saturating_add(DELEGATE_TIMEOUT_MARGIN_SECS))
    } else if tool == TOOL_PROPOSE_CHANGES {
        Duration::from_secs(PROPOSAL_WAIT_SECS)
    } else {
        SOCKET_IO_TIMEOUT
    }
}

/// Runs on a socket worker thread: asks the logic and waits for its answer.
fn wait_for(
    ask: &Sender<Call>,
    caller: CallerIdentity,
    tool: String,
    arguments: Value,
) -> ToolCallOutcome {
    // The bridge answers the documentation tools itself; this covers direct socket callers.
    if let Some(outcome) = docs::call_tool(&tool, &arguments) {
        return outcome;
    }
    let wait = longest_wait(&tool);
    let (reply, answer) = mpsc::sync_channel(1);
    let call = Call {
        caller,
        tool,
        arguments,
        reply,
    };
    if ask.send_blocking(call).is_err() {
        return ToolCallOutcome::Err(ENDS.to_owned());
    }
    answer.recv_timeout(wait).unwrap_or_else(|err| {
        ToolCallOutcome::Err(match err {
            mpsc::RecvTimeoutError::Timeout => String::from("Timed out waiting for CresoEdit."),
            mpsc::RecvTimeoutError::Disconnected => ENDS.to_owned(),
        })
    })
}

fn answers(asked: Receiver<Call>, cx: &Cx<'_>) -> Task<()> {
    cx.spawn(async move |cx| {
        while let Ok(call) = asked.recv().await {
            cx.update(|cx| answer(call, cx));
        }
    })
}

fn answer(call: Call, cx: &mut Cx<'_>) {
    if DELEGATION_TOOLS.contains(&&*call.tool) {
        delegate(call, cx);
        return;
    }
    // Chats that started earlier keep their tools: the ones turned off since are refused.
    if !cx.settings().is_some_and(|settings| settings.tools.inspect) {
        call.refuse(OFF);
        return;
    }
    if call.tool == TOOL_LIST_ACTIVE_AGENTS {
        let agents = AgentRegistry::agents_snapshot(cx);
        // It looks which repository each one works in.
        let find = cx.background_executor().spawn(async move {
            let agents = filter_and_format_agents(&agents, &call.caller, unix_secs());
            let outcome = encoded(&agents);
            call.answer(outcome);
        });
        find.detach();
        return;
    }
    if call.tool == TOOL_PROPOSE_CHANGES {
        let Call {
            caller,
            arguments,
            reply,
            ..
        } = call;
        let answer = move |result| {
            let outcome = match result {
                Ok(text) => ToolCallOutcome::Ok(text),
                Err(text) => ToolCallOutcome::Err(text),
            };
            // The agent may be gone meanwhile.
            let _ = reply.try_send(outcome);
        };
        AgentRegistry::propose_setup(caller, arguments, answer, cx);
        return;
    }
    let question = Question::Tool {
        caller: call.caller.clone(),
        tool: call.tool.clone(),
        arguments: call.arguments.clone(),
    };
    let answered = cx.ask_editor(question);
    let wait = cx.spawn(async move |_| {
        match answered.recv().await {
            Ok(EditorAnswer::Tool(Ok(text))) => call.answer(ToolCallOutcome::Ok(text)),
            Ok(EditorAnswer::Tool(Err(text))) => call.answer(ToolCallOutcome::Err(text)),
            // There is none, or it closed before it answered.
            _ => call.refuse(NO_EDITOR),
        }
    });
    wait.detach();
}

fn delegate(call: Call, cx: &mut Cx<'_>) {
    if !call.caller.access.delegate {
        call.refuse("Delegation is not turned on for this chat.");
        return;
    }
    let request = if call.tool == TOOL_LIST_DELEGATION_TARGETS {
        None
    } else {
        match DelegationRequest::parse(&call.tool, &call.arguments) {
            Ok(request) => Some(request),
            Err(error) => return call.refuse(&error),
        }
    };
    let runs = matches!(
        request,
        Some(DelegationRequest::Start(_) | DelegationRequest::Continue { .. })
    );
    let caller = &call.caller;
    let (project, chat_id) = (caller.project_root.clone(), caller.chat_id.clone());
    let cwd = caller.cwd.clone();
    AgentRegistry::delegate(&project, chat_id, cwd, request, cx, move |result, _| {
        call.answer(match result {
            Ok(value) => delegated(&value, runs),
            Err(error) => ToolCallOutcome::Err(error),
        });
    });
}

/// `runs`: the call asked for a run, which may have failed.
fn delegated(value: &Value, runs: bool) -> ToolCallOutcome {
    let outcome = encoded(value);
    let status = value.get("status").and_then(Value::as_str);
    let failed = matches!(status, Some("failed" | "cancelled" | "timed_out"));
    let rejected = value.get("run_id").is_none();
    if failed && (runs || rejected) {
        ToolCallOutcome::Err(outcome.text().to_owned())
    } else {
        outcome
    }
}

fn encoded(payload: &Value) -> ToolCallOutcome {
    match serde_json::to_string_pretty(payload) {
        Ok(text) => ToolCallOutcome::Ok(text),
        Err(err) => ToolCallOutcome::Err(format!("Failed to format tool output: {err}")),
    }
}

#[cfg(test)]
mod tests;
