//! Multi-session coordinator (`AgentHub`) allowing parallel agents across providers.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;

use async_channel::{Receiver, Sender};

use crate::protocol::acp::{list_acp_sessions_once, run_acp_session};
use crate::protocol::codex::{list_codex_threads_once, run_codex_session};
use crate::{
    AccountProfile, AgentError, AgentEvent, ApprovalMode, ContextAttachment, LocalSessionId,
    ProviderId,
};

/// Commands sent from the UI/caller into a live background agent session thread.
#[derive(Debug, Clone)]
pub enum SessionCommand {
    /// Sends a user prompt along with optional editor context attachments.
    SendPrompt {
        /// User prompt text.
        prompt: String,
        /// Optional code/file attachments.
        attachments: Vec<ContextAttachment>,
    },
    /// Updates a runtime option (model, reasoning effort, mode).
    SetConfigOption {
        /// Option identifier.
        option_id: String,
        /// Selected value.
        value: String,
    },
    /// Answers an active permission/approval prompt.
    RespondPermission {
        /// Request identifier from [`crate::PermissionRequest::request_id`].
        request_id: String,
        /// Chosen option ID (empty string cancels/denies).
        option_id: String,
    },
    /// Answers a blocking Cursor `cursor/create_plan` request.
    RespondPlan {
        /// Request identifier from [`crate::AgentPlan::request_id`].
        request_id: String,
        /// Whether the user accepted the plan.
        accepted: bool,
        /// Optional rejection reason forwarded to the agent.
        reason: Option<String>,
    },
    /// Updates whether Codex `workspace-write` turns allow outbound network.
    SetCodexNetworkAccess(bool),
    /// Cancels the currently streaming turn.
    CancelTurn,
    /// Rewinds the Codex thread before applying a confirmed file preview.
    Rewind {
        /// Confirmed preview.
        plan: crate::RewindPlan,
        /// Completion reply.
        result: Sender<Result<crate::RewindPlan, AgentError>>,
    },
    /// Re-fetches the persisted chat history for this provider/profile.
    RefreshSessions,
    /// Re-fetches live quota/usage telemetry.
    RefreshUsage,
    /// Gracefully terminates the subprocess and stops the session thread.
    Close,
}

#[derive(Debug)]
struct LiveSession {
    provider: ProviderId,
    cmd_tx: Sender<SessionCommand>,
}

/// Parameters needed to launch a new or resumed parallel agent session.
#[derive(Debug, Clone)]
pub struct SessionLaunchSpec {
    /// Target CLI provider.
    pub provider: ProviderId,
    /// Resolved executable path.
    pub binary: PathBuf,
    /// Account profile (controls `CODEX_HOME` / `CURSOR_CONFIG_DIR`).
    pub profile: Option<AccountProfile>,
    /// Project working directory.
    pub cwd: PathBuf,
    /// Optional native session/thread ID to resume instead of starting fresh.
    pub resume_remote_id: Option<String>,
    /// Optional model ID to activate immediately once the session connects.
    pub initial_model: Option<String>,
    /// Optional non-model config values (e.g. reasoning effort) applied on connect.
    pub initial_config: BTreeMap<String, String>,
    /// Active approval policy applied to protocol-level approval hooks.
    pub approval_mode: ApprovalMode,
    /// Whether Codex sandbox turns should allow outbound network access.
    pub codex_network_access: bool,
    /// Lightweight text-only turn (commit message): fast model, low effort, read-only Codex.
    pub oneshot_text: bool,
}

/// Pure-Rust coordinator managing any number of concurrent agent subprocesses.
#[derive(Debug)]
pub struct AgentHub {
    next_id: AtomicU64,
    sessions: BTreeMap<LocalSessionId, LiveSession>,
    event_tx: Sender<AgentEvent>,
    event_rx: Receiver<AgentEvent>,
}

impl Default for AgentHub {
    fn default() -> Self {
        Self::new()
    }
}

impl AgentHub {
    /// Creates a new empty hub with a unified async event stream.
    pub fn new() -> Self {
        let (event_tx, event_rx) = async_channel::unbounded();
        Self {
            next_id: AtomicU64::new(1),
            sessions: BTreeMap::new(),
            event_tx,
            event_rx,
        }
    }

    /// Returns a cloneable receiver for all events across all concurrent agent sessions.
    pub fn event_receiver(&self) -> Receiver<AgentEvent> {
        self.event_rx.clone()
    }

    /// Spawns a new concurrent agent session on a dedicated background thread and returns its
    /// local hub session ID.
    ///
    /// # Errors
    ///
    /// Returns [`AgentError::Io`] if the worker thread cannot be spawned.
    pub fn spawn_session(&mut self, spec: SessionLaunchSpec) -> Result<LocalSessionId, AgentError> {
        let local_id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (cmd_tx, cmd_rx) = async_channel::unbounded();
        let event_tx = self.event_tx.clone();
        let provider = spec.provider;

        thread::Builder::new()
            .name(format!("creso-agent-{}-{local_id}", provider.as_str()))
            .spawn(move || match provider {
                ProviderId::Antigravity
                | ProviderId::Cursor
                | ProviderId::Claude
                | ProviderId::OpenCode
                | ProviderId::Pi => {
                    run_acp_session(local_id, &spec, &cmd_rx, &event_tx);
                }
                ProviderId::Codex => {
                    run_codex_session(local_id, &spec, &cmd_rx, &event_tx);
                }
            })?;

        self.sessions
            .insert(local_id, LiveSession { provider, cmd_tx });
        Ok(local_id)
    }

    /// Sends a user prompt to a live session.
    ///
    /// # Errors
    ///
    /// Returns [`AgentError::UnknownSession`] or [`AgentError::ProcessExited`].
    pub fn send_prompt(
        &self,
        local_id: LocalSessionId,
        prompt: String,
        attachments: Vec<ContextAttachment>,
    ) -> Result<(), AgentError> {
        self.send_command(
            local_id,
            SessionCommand::SendPrompt {
                prompt,
                attachments,
            },
        )
    }

    /// Updates a runtime configuration option (model, effort, mode) on a live session.
    ///
    /// # Errors
    ///
    /// Returns [`AgentError::UnknownSession`] or [`AgentError::ProcessExited`].
    pub fn set_config_option(
        &self,
        local_id: LocalSessionId,
        option_id: String,
        value: String,
    ) -> Result<(), AgentError> {
        self.send_command(
            local_id,
            SessionCommand::SetConfigOption { option_id, value },
        )
    }

    /// Answers a pending permission/approval request for a live session.
    ///
    /// # Errors
    ///
    /// Returns [`AgentError::UnknownSession`] or [`AgentError::ProcessExited`].
    pub fn respond_permission(
        &self,
        local_id: LocalSessionId,
        request_id: String,
        option_id: String,
    ) -> Result<(), AgentError> {
        self.send_command(
            local_id,
            SessionCommand::RespondPermission {
                request_id,
                option_id,
            },
        )
    }

    /// Accepts or rejects a pending Cursor plan approval request.
    ///
    /// # Errors
    ///
    /// Returns [`AgentError::UnknownSession`] or [`AgentError::ProcessExited`].
    pub fn respond_plan(
        &self,
        local_id: LocalSessionId,
        request_id: String,
        accepted: bool,
        reason: Option<String>,
    ) -> Result<(), AgentError> {
        self.send_command(
            local_id,
            SessionCommand::RespondPlan {
                request_id,
                accepted,
                reason,
            },
        )
    }

    /// Broadcasts Codex network-access preference to all live agent sessions.
    pub fn set_codex_network_access_all(&self, enabled: bool) {
        for live in self.sessions.values() {
            let _ = live
                .cmd_tx
                .send_blocking(SessionCommand::SetCodexNetworkAccess(enabled));
        }
    }

    /// Requests cancellation of an in-flight turn.
    ///
    /// # Errors
    ///
    /// Returns [`AgentError::UnknownSession`] or [`AgentError::ProcessExited`].
    pub fn cancel_turn(&self, local_id: LocalSessionId) -> Result<(), AgentError> {
        self.send_command(local_id, SessionCommand::CancelTurn)
    }

    /// Triggers a refresh of usage/rate limits on a live session.
    ///
    /// # Errors
    ///
    /// Returns [`AgentError::UnknownSession`] or [`AgentError::ProcessExited`].
    pub fn refresh_usage(&self, local_id: LocalSessionId) -> Result<(), AgentError> {
        self.send_command(local_id, SessionCommand::RefreshUsage)
    }

    /// Triggers an asynchronous session-history query for a provider/profile.
    /// Uses an existing live session if available, or spawns a short-lived query thread.
    pub fn query_sessions_async(
        &self,
        provider: ProviderId,
        binary: PathBuf,
        profile: Option<AccountProfile>,
        cwd: PathBuf,
    ) {
        if let Some((&id, _)) = self
            .sessions
            .iter()
            .find(|(_, live)| live.provider == provider)
        {
            let _ = self.send_command(id, SessionCommand::RefreshSessions);
            return;
        }
        let tx = self.event_tx.clone();
        let _ = thread::Builder::new()
            .name(format!("creso-list-{}", provider.as_str()))
            .spawn(move || {
                let result = match provider {
                    ProviderId::Antigravity
                    | ProviderId::Cursor
                    | ProviderId::Claude
                    | ProviderId::OpenCode
                    | ProviderId::Pi => {
                        list_acp_sessions_once(provider, &binary, profile.as_ref(), &cwd)
                    }
                    ProviderId::Codex => list_codex_threads_once(&binary, profile.as_ref(), &cwd),
                };
                if let Ok(sessions) = result {
                    let _ = tx.send_blocking(AgentEvent::SessionsListed {
                        provider,
                        profile_id: profile.map(|p| p.id),
                        sessions,
                    });
                }
            });
    }

    /// Closes a single live session and terminates its subprocess.
    pub fn close_session(&mut self, local_id: LocalSessionId) {
        if let Some(live) = self.sessions.remove(&local_id) {
            let _ = live.cmd_tx.send_blocking(SessionCommand::Close);
        }
    }

    /// Terminates all active agent subprocesses (called on workspace shutdown).
    pub fn shutdown_all(&mut self) {
        let ids: Vec<LocalSessionId> = self.sessions.keys().copied().collect();
        for id in ids {
            self.close_session(id);
        }
    }

    /// Returns the number of live sessions currently tracked.
    pub fn active_count(&self) -> usize {
        self.sessions.len()
    }

    /// Sends a confirmed rewind to the live Codex session thread.
    ///
    /// # Errors
    /// Returns an error when the live session is unavailable.
    pub fn rewind(
        &self,
        local_id: LocalSessionId,
        plan: crate::RewindPlan,
    ) -> Result<Receiver<Result<crate::RewindPlan, AgentError>>, AgentError> {
        let (result, receiver) = async_channel::bounded(1);
        self.send_command(local_id, SessionCommand::Rewind { plan, result })?;
        Ok(receiver)
    }

    fn send_command(
        &self,
        local_id: LocalSessionId,
        cmd: SessionCommand,
    ) -> Result<(), AgentError> {
        let Some(live) = self.sessions.get(&local_id) else {
            return Err(AgentError::UnknownSession(local_id));
        };
        live.cmd_tx
            .send_blocking(cmd)
            .map_err(|_| AgentError::ProcessExited(format!("session #{local_id}")))
    }
}

impl Drop for AgentHub {
    fn drop(&mut self) {
        self.shutdown_all();
    }
}

pub use crate::prompt_format::{
    ACCOUNT_SWITCH_HANDOFF_BUDGET, format_account_switch_handoff, format_prompt_with_attachments,
};

#[cfg(test)]
mod tests {
    use std::fs;
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;
    use std::time::{Duration, Instant};

    use super::*;

    #[test]
    fn routes_commands_and_closes_only_the_selected_session()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut hub = AgentHub::new();
        let (first_tx, first_rx) = async_channel::unbounded();
        let (second_tx, second_rx) = async_channel::unbounded();
        hub.sessions.extend([
            (
                1,
                LiveSession {
                    provider: ProviderId::Codex,
                    cmd_tx: first_tx,
                },
            ),
            (
                2,
                LiveSession {
                    provider: ProviderId::Claude,
                    cmd_tx: second_tx,
                },
            ),
        ]);

        hub.cancel_turn(2)?;
        assert!(matches!(second_rx.try_recv()?, SessionCommand::CancelTurn));
        assert!(first_rx.is_empty());
        hub.close_session(2);
        assert!(matches!(second_rx.try_recv()?, SessionCommand::Close));
        assert_eq!(hub.active_count(), 1);
        assert!(matches!(
            hub.cancel_turn(2),
            Err(AgentError::UnknownSession(2))
        ));

        hub.shutdown_all();
        assert!(matches!(first_rx.try_recv()?, SessionCommand::Close));
        assert_eq!(hub.active_count(), 0);
        Ok(())
    }

    #[test]
    fn reports_disconnected_worker_for_a_tracked_session() {
        let mut hub = AgentHub::new();
        let (cmd_tx, cmd_rx) = async_channel::unbounded();
        hub.sessions.insert(
            7,
            LiveSession {
                provider: ProviderId::Codex,
                cmd_tx,
            },
        );
        drop(cmd_rx);

        assert!(matches!(
            hub.cancel_turn(7),
            Err(AgentError::ProcessExited(detail)) if detail == "session #7"
        ));
    }

    #[cfg(unix)]
    fn write_mock_acp(dir: &std::path::Path) -> Result<PathBuf, std::io::Error> {
        let acp_script = dir.join("mock-acp");
        fs::write(
            &acp_script,
            r#"#!/usr/bin/env python3
import json, os, sys
provider = os.path.basename(sys.argv[0])
claude = provider == "mock-acp" and sys.argv[1:] == []
assert sys.argv[1:] == ([] if claude or provider == "pi-acp" else ["acp"])
if claude:
    assert os.environ["CLAUDE_CONFIG_DIR"] == os.getcwd()
current_model = "gemini-pro"
pending_prompt = None
for raw in sys.stdin:
    raw = raw.strip()
    if not raw: continue
    msg = json.loads(raw)
    m, rid = msg.get("method"), msg.get("id")
    if m == "initialize":
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {"protocolVersion": 1, "agentInfo": {"version": "0.0.35"}, "agentCapabilities": {"promptCapabilities": {"image": True}}}}), flush=True)
    elif m == "session/new":
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {"sessionId": "acp-1", "configOptions": [{"id": "model", "category": "model", "name": "Model", "currentValue": current_model, "options": [{"value": "gemini-pro", "name": "Gemini Pro"}, {"value": "gemini-ultra", "name": "Gemini Ultra"}]}]}}), flush=True)
    elif m == "session/set_config_option":
        params = msg.get("params", {})
        if params.get("configId") == "model":
            current_model = params.get("value", current_model)
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {"configOptions": [{"id": "model", "category": "model", "name": "Model", "currentValue": current_model, "options": [{"value": "gemini-pro", "name": "Gemini Pro"}, {"value": "gemini-ultra", "name": "Gemini Ultra"}]}]}}), flush=True)
    elif m == "session/load":
        assert claude and msg["params"]["sessionId"] == "claude-existing"
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {}}), flush=True)
    elif m == "session/list":
        sessions = [{"sessionId": "claude-existing", "title": "Claude session", "cwd": os.getcwd()}] if claude else []
        if provider in ("opencode", "pi-acp"):
            sessions = [{"sessionId": "existing", "title": provider, "cwd": os.getcwd()}]
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {"sessions": sessions}}), flush=True)
    elif m == "session/prompt":
        prompt = msg["params"]["prompt"]
        if prompt == [{"type": "text", "text": "Wait for cancellation"}]:
            pending_prompt = rid
            continue
        if provider in ("opencode", "pi-acp"):
            assert current_model == "gemini-ultra"
            assert prompt == [{"type": "text", "text": "Hello"}], prompt
        else:
            assert len(prompt) == 1 and prompt[0]["type"] == "image" and prompt[0]["mimeType"] == "image/png" and prompt[0]["data"], prompt
        if claude:
            print(json.dumps({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "claude-existing", "update": {"sessionUpdate": "plan", "entries": [{"content": "Review changes", "priority": "high", "status": "in_progress"}]}}}), flush=True)
        print(json.dumps({"jsonrpc": "2.0", "method": "session/update", "params": {"update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "Hello from ACP"}}}}), flush=True)
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {"stopReason": "end_turn", "usage": {"inputTokens": 200, "outputTokens": 50}}}), flush=True)
    elif m == "session/cancel":
        if pending_prompt is None:
            sys.exit("Cancellation arrived before the prompt")
        print(json.dumps({"jsonrpc": "2.0", "id": pending_prompt, "result": {"stopReason": "cancelled"}}), flush=True)
        pending_prompt = None
"#,
        )?;
        fs::set_permissions(&acp_script, fs::Permissions::from_mode(0o755))?;
        Ok(acp_script)
    }

    #[cfg(unix)]
    fn write_mock_codex(dir: &std::path::Path) -> Result<PathBuf, std::io::Error> {
        let codex_script = dir.join("mock-codex");
        fs::write(
            &codex_script,
            r#"#!/usr/bin/env python3
import json, os, sys
email, used_percent = "dev@example.com", 42.0
saved_name = None
def reply(rid, result):
    print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": result}), flush=True)
def notify(method, params):
    print(json.dumps({"jsonrpc": "2.0", "method": method, "params": params}), flush=True)
for raw in sys.stdin:
    raw = raw.strip()
    if not raw: continue
    msg = json.loads(raw)
    m, rid = msg.get("method"), msg.get("id")
    if m == "initialize":
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {"userAgent": "mock"}}), flush=True)
    elif m == "account/read":
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {"account": {"email": email, "planType": "pro"}}}), flush=True)
    elif m == "account/rateLimits/read":
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {"rateLimits": {"primary": {"usedPercent": used_percent, "windowDurationMins": 300}}}}), flush=True)
    elif m == "model/list":
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {"data": [{"id": "gpt-5-codex", "displayName": "GPT-5 Codex", "isDefault": True}, {"id": "gpt-5.4", "displayName": "GPT-5.4", "isDefault": False}]}}), flush=True)
    elif m == "config/read":
        reply(rid, {"config": {"developer_instructions": "Workspace instructions.", "mcp_servers": {"example": {"enabled": True}}}})
    elif m == "thread/start" and msg["params"].get("ephemeral"):
        assert msg["params"]["config"]["mcp_servers"]["example"]["enabled"] is False
        assert msg["params"]["environments"] == []
        reply(rid, {"thread": {"id": "title-thread", "ephemeral": True}, "sandbox": {"type": "readOnly"}})
    elif m == "thread/start":
        instructions = msg["params"]["developerInstructions"]
        assert instructions.startswith("Workspace instructions.\n\n")
        assert "Prefer apply_patch" in instructions
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {"thread": {"id": "thr-1"}}}), flush=True)
    elif m == "thread/read":
        reply(rid, {"thread": {"id": "thr-1", "name": saved_name}})
    elif m == "thread/name/set":
        assert msg["params"] == {"threadId": "thr-1", "name": "Greet Codex"}
        saved_name = msg["params"]["name"]
        reply(rid, {})
    elif m == "turn/start" and msg["params"]["threadId"] == "title-thread":
        assert msg["params"]["input"] == [{"type": "text", "text": "Hi Codex"}]
        assert msg["params"]["outputSchema"]["required"] == ["title"]
        reply(rid, {"turn": {"id": "title-turn"}})
        notify("item/completed", {"threadId": "title-thread", "turnId": "title-turn", "item": {"type": "agentMessage", "text": json.dumps({"title": "Greet Codex"})}})
        notify("turn/completed", {"threadId": "title-thread", "turn": {"id": "title-turn", "status": "completed"}})
    elif m == "thread/list":
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {"data": []}}), flush=True)
    elif m == "thread/turns/list":
        assert msg["params"] == {"threadId": "thr-1", "sortDirection": "desc", "limit": 1}
        reply(rid, {"data": [{"id": "turn-1"}]})
    elif m == "thread/revert":
        assert msg["params"] == {"threadId": "thr-1", "beforeTurnId": "turn-1"}
        reply(rid, {"thread": {"id": "thr-1"}})
    elif m == "turn/start":
        prompt = msg["params"]["input"]
        assert len(prompt) == 2 and prompt[0] == {"type": "text", "text": "Hi Codex"} and prompt[1]["type"] == "image" and prompt[1]["url"].startswith("data:image/png;base64,"), prompt
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {"turn": {"id": "turn-1"}}}), flush=True)
        email, used_percent = "second@example.com", 0.0
        print(json.dumps({"jsonrpc": "2.0", "method": "account/updated", "params": {"authMode": "chatgpt", "planType": "pro"}}), flush=True)
        print(json.dumps({"jsonrpc": "2.0", "method": "item/agentMessage/delta", "params": {"delta": "Hello from Codex"}}), flush=True)
        print(json.dumps({"jsonrpc": "2.0", "method": "thread/tokenUsage/updated", "params": {"tokenUsage": {"total": {"inputTokens": 120, "outputTokens": 45}}}}), flush=True)
        with open("shared.txt", "a") as file:
            file.write("agent edit\n")
        notify("item/completed", {"threadId": "thr-1", "turnId": "turn-1", "item": {
            "type": "fileChange", "status": "completed", "id": "path-edit", "changes": [
                {"path": os.path.abspath("shared.txt"), "kind": {"type": "update", "move_path": None}, "diff": "@@ -1 +1,2 @@\n before\n+agent edit\n"}
            ]
        }})
        with open("shell.txt", "w") as file:
            file.write("shell edit\n")
        notify("item/completed", {"threadId": "thr-1", "turnId": "turn-1", "item": {
            "type": "commandExecution", "status": "completed", "id": "shell-edit"
        }})
        notify("turn/completed", {"threadId": "thr-1", "turn": {"id": "turn-1", "status": "completed"}})
"#,
        )?;
        fs::set_permissions(&codex_script, fs::Permissions::from_mode(0o755))?;
        Ok(codex_script)
    }

    #[cfg(unix)]
    fn mock_clipboard_image() -> Result<ContextAttachment, Box<dyn std::error::Error>> {
        let rgba = image::DynamicImage::new_rgb8(1, 1);
        let mut png = std::io::Cursor::new(Vec::new());
        rgba.write_to(&mut png, image::ImageFormat::Png)?;
        Ok(ContextAttachment {
            label: "Screenshot".into(),
            path: PathBuf::new(),
            line_range: None,
            snippet: None,
            image: Some(crate::AttachedImage::from_bytes(png.get_ref())?),
            prompt_skill: false,
            inline_range: None,
        })
    }

    #[cfg(unix)]
    fn spawn_mock_session(
        hub: &mut AgentHub,
        cwd: &std::path::Path,
        provider: ProviderId,
        binary: PathBuf,
        model: &str,
    ) -> Result<LocalSessionId, AgentError> {
        hub.spawn_session(SessionLaunchSpec {
            provider,
            binary,
            profile: None,
            cwd: cwd.to_path_buf(),
            resume_remote_id: None,
            initial_model: Some(model.into()),
            initial_config: BTreeMap::new(),
            approval_mode: ApprovalMode::Ask,
            codex_network_access: true,
            oneshot_text: false,
        })
    }

    #[cfg(unix)]
    fn spawn_mock_sessions(
        hub: &mut AgentHub,
        cwd: &std::path::Path,
    ) -> Result<(LocalSessionId, LocalSessionId), Box<dyn std::error::Error>> {
        let acp_script = write_mock_acp(cwd)?;
        let codex_script = write_mock_codex(cwd)?;
        let acp = spawn_mock_session(
            hub,
            cwd,
            ProviderId::Antigravity,
            acp_script,
            "gemini-ultra",
        )?;
        let codex = spawn_mock_session(hub, cwd, ProviderId::Codex, codex_script, "gpt-5.4")?;
        Ok((acp, codex))
    }

    #[cfg(unix)]
    #[test]
    fn mock_acp_and_codex_sessions_run_in_parallel() -> Result<(), Box<dyn std::error::Error>> {
        let temp = tempfile::tempdir()?;
        let mut hub = AgentHub::new();
        let rx = hub.event_receiver();
        let (acp_id, codex_id) = spawn_mock_sessions(&mut hub, temp.path())?;
        let screenshot = mock_clipboard_image()?;

        let deadline = Instant::now() + Duration::from_secs(8);
        let (mut acp_text, mut codex_text) = (String::new(), String::new());
        let (mut acp_done, mut codex_done) = (false, false);
        let mut acp_cancelled = false;
        let (mut acp_model, mut codex_model) = (None, None);
        let (mut acp_tokens_seen, mut codex_quota_seen, mut codex_tokens_seen) =
            (false, false, false);

        let mut codex_title = None;
        while Instant::now() < deadline
            && !(acp_done && codex_done && !acp_text.is_empty() && codex_title.is_some())
        {
            if let Ok(event) = rx.try_recv() {
                match event {
                    AgentEvent::Connected {
                        local_id,
                        config_options,
                        ..
                    } => {
                        let model = config_options
                            .into_iter()
                            .find(crate::ConfigOption::is_model_option)
                            .map(|opt| opt.current_value);
                        if local_id == acp_id {
                            acp_model = model;
                            hub.send_prompt(acp_id, "Wait for cancellation".into(), Vec::new())?;
                            hub.cancel_turn(acp_id)?;
                        } else if local_id == codex_id {
                            codex_model = model;
                            hub.send_prompt(codex_id, "Hi Codex".into(), vec![screenshot.clone()])?;
                        }
                    }
                    AgentEvent::TextDelta { local_id, delta } if local_id == acp_id => {
                        acp_text.push_str(&delta);
                    }
                    AgentEvent::TextDelta { local_id, delta } if local_id == codex_id => {
                        codex_text.push_str(&delta);
                    }
                    AgentEvent::TitleUpdated {
                        local_id,
                        remote_session_id,
                        title,
                    } if local_id == codex_id && remote_session_id == "thr-1" => {
                        codex_title = Some(title);
                    }
                    AgentEvent::UsageUpdated { local_id, usage } if local_id == acp_id => {
                        acp_tokens_seen |= usage.total_tokens() == 250;
                    }
                    AgentEvent::AccountUpdated {
                        local_id,
                        account_label,
                        usage,
                    } if local_id == codex_id => {
                        codex_quota_seen |= account_label.as_deref()
                            == Some("second@example.com (pro)")
                            && usage
                                .quota_windows
                                .first()
                                .is_some_and(|window| window.used_percent.abs() < f32::EPSILON);
                    }
                    AgentEvent::UsageUpdated { local_id, usage } if local_id == codex_id => {
                        codex_tokens_seen |= usage.total_tokens() == 165;
                    }
                    AgentEvent::TurnCompleted {
                        local_id,
                        stop_reason,
                    } if local_id == acp_id => {
                        if stop_reason.as_deref() == Some("cancelled") {
                            acp_cancelled = true;
                            hub.send_prompt(acp_id, String::new(), vec![screenshot.clone()])?;
                        } else {
                            acp_done = true;
                        }
                    }
                    AgentEvent::TurnCompleted { local_id, .. } if local_id == codex_id => {
                        codex_done = true;
                    }
                    _ => {}
                }
            } else {
                thread::sleep(Duration::from_millis(15));
            }
        }

        hub.shutdown_all();
        assert_eq!(acp_model.as_deref(), Some("gemini-ultra"));
        assert_eq!(codex_model.as_deref(), Some("gpt-5.4"));
        assert!(acp_cancelled);
        assert_eq!(acp_text, "Hello from ACP");
        assert_eq!(codex_text, "Hello from Codex");
        assert_eq!(codex_title.as_deref(), Some("Greet Codex"));
        assert!(acp_tokens_seen);
        assert!(codex_quota_seen);
        assert!(codex_tokens_seen);
        Ok(())
    }
    #[cfg(unix)]
    #[test]
    fn codex_rewind_restores_ignored_patch_edits_and_reports_unrecorded_tools()
    -> Result<(), Box<dyn std::error::Error>> {
        let temp = tempfile::tempdir()?;
        fs::write(temp.path().join(".gitignore"), "shared.txt\n")?;
        fs::write(temp.path().join("shared.txt"), "before\n")?;
        let git = |args: &[&str]| {
            std::process::Command::new("git")
                .args(args)
                .current_dir(temp.path())
                .status()
        };
        assert!(git(&["init", "--quiet"])?.success());
        assert!(git(&["check-ignore", "--quiet", "shared.txt"])?.success());
        let mut hub = AgentHub::new();
        let rx = hub.event_receiver();
        let local = spawn_mock_session(
            &mut hub,
            temp.path(),
            ProviderId::Codex,
            write_mock_codex(temp.path())?,
            "gpt-5.4",
        )?;
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut checkpoint = None;
        while Instant::now() < deadline {
            match rx.try_recv() {
                Ok(AgentEvent::Connected { .. }) => {
                    hub.send_prompt(local, "Hi Codex".into(), vec![mock_clipboard_image()?])?;
                }
                Ok(AgentEvent::CodexCheckpointRecorded {
                    checkpoint: recorded,
                    ..
                }) => {
                    checkpoint = Some(recorded);
                    break;
                }
                Ok(_) => {}
                Err(_) => thread::sleep(Duration::from_millis(15)),
            }
        }
        let checkpoint = checkpoint.ok_or("Missing checkpoint from Codex")?;
        let protected = std::collections::BTreeSet::new();
        let plan = crate::RewindPlan::preview(temp.path(), &[checkpoint], &protected)?;
        assert!(plan.has_untracked_tools());
        let reply = hub.rewind(local, plan)?;
        let confirmed = reply.recv_blocking()??;
        let result = confirmed.apply(&protected);
        assert!(result.has_untracked_tools);
        assert_eq!(
            result.restored,
            [temp.path().canonicalize()?.join("shared.txt")]
        );
        assert_eq!(
            fs::read_to_string(temp.path().join("shared.txt"))?,
            "before\n"
        );
        assert_eq!(
            fs::read_to_string(temp.path().join("shell.txt"))?,
            "shell edit\n"
        );
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn new_providers_list_sessions_and_complete_acp_turns() -> Result<(), Box<dyn std::error::Error>>
    {
        let temp = tempfile::tempdir()?;
        let cwd = temp.path().canonicalize()?;
        let mut hub = AgentHub::new();
        let rx = hub.event_receiver();

        for (provider, executable) in [
            (ProviderId::OpenCode, "opencode"),
            (ProviderId::Pi, "pi-acp"),
        ] {
            let binary = cwd.join(executable);
            fs::rename(write_mock_acp(&cwd)?, &binary)?;
            hub.query_sessions_async(provider, binary.clone(), None, cwd.clone());
            let local_id = hub.spawn_session(SessionLaunchSpec {
                provider,
                binary,
                profile: None,
                cwd: cwd.clone(),
                resume_remote_id: None,
                initial_model: Some(String::from("gemini-ultra")),
                initial_config: BTreeMap::new(),
                approval_mode: ApprovalMode::Ask,
                codex_network_access: true,
                oneshot_text: false,
            })?;

            let (mut listed, mut streamed, mut completed) = (false, false, false);
            let deadline = Instant::now() + Duration::from_secs(8);
            while Instant::now() < deadline && !(listed && streamed && completed) {
                match rx.try_recv() {
                    Ok(AgentEvent::SessionsListed {
                        provider: actual,
                        sessions,
                        ..
                    }) => {
                        assert_eq!(actual, provider);
                        assert_eq!(
                            sessions.first().map(|session| session.session_id.as_str()),
                            Some("existing")
                        );
                        listed = true;
                    }
                    Ok(AgentEvent::Connected { config_options, .. }) => {
                        assert_eq!(
                            config_options
                                .first()
                                .map(|option| option.current_value.as_str()),
                            Some("gemini-ultra")
                        );
                        hub.send_prompt(local_id, String::from("Hello"), Vec::new())?;
                    }
                    Ok(AgentEvent::TextDelta { delta, .. }) => {
                        streamed |= delta == "Hello from ACP";
                    }
                    Ok(AgentEvent::TurnCompleted { stop_reason, .. }) => {
                        assert_eq!(stop_reason.as_deref(), Some("end_turn"));
                        completed = true;
                    }
                    Ok(AgentEvent::Error { message, .. }) => return Err(message.into()),
                    Ok(_) => {}
                    Err(_) => thread::sleep(Duration::from_millis(15)),
                }
            }
            assert!(
                listed && streamed && completed,
                "{provider}: listed={listed}, streamed={streamed}, completed={completed}"
            );
            hub.close_session(local_id);
        }
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn claude_resumes_with_profile_and_streams_acp_plan() -> Result<(), Box<dyn std::error::Error>>
    {
        let temp = tempfile::tempdir()?;
        let cwd = temp.path().canonicalize()?;
        let binary = write_mock_acp(&cwd)?;
        let provider = ProviderId::Claude;
        let profile = AccountProfile {
            id: String::from("claude-work"),
            provider,
            label: String::from("Work"),
            account_hint: None,
            config_dir: Some(cwd.clone()),
            is_default: false,
        };
        let sessions = list_acp_sessions_once(provider, &binary, Some(&profile), &cwd)?;
        let summary = sessions.first().ok_or("Expected a Claude session")?;
        assert_eq!(summary.provider, provider);
        assert_eq!(summary.profile_id.as_deref(), Some("claude-work"));
        assert_eq!(summary.session_id, "claude-existing");

        let mut hub = AgentHub::new();
        let rx = hub.event_receiver();
        let local_id = hub.spawn_session(SessionLaunchSpec {
            provider,
            binary,
            profile: Some(profile),
            cwd,
            resume_remote_id: Some(summary.session_id.clone()),
            initial_model: None,
            initial_config: BTreeMap::new(),
            approval_mode: ApprovalMode::Ask,
            codex_network_access: true,
            oneshot_text: false,
        })?;
        let deadline = Instant::now() + Duration::from_secs(8);
        let mut plan_seen = false;
        let mut turn_completed = false;
        while Instant::now() < deadline && !(plan_seen && turn_completed) {
            match rx.try_recv() {
                Ok(AgentEvent::Connected {
                    remote_session_id,
                    supports_images,
                    ..
                }) => {
                    assert_eq!(remote_session_id, "claude-existing");
                    assert!(supports_images);
                    hub.send_prompt(local_id, String::new(), vec![mock_clipboard_image()?])?;
                }
                Ok(AgentEvent::AcpPlanUpdated { todos, .. }) => {
                    assert_eq!(todos.len(), 1);
                    let todo = todos.first().ok_or("Expected an ACP plan entry")?;
                    assert_eq!(todo.content, "Review changes");
                    assert_eq!(todo.status, crate::PlanTodoStatus::InProgress);
                    plan_seen = true;
                }
                Ok(AgentEvent::TurnCompleted { stop_reason, .. }) => {
                    assert_eq!(stop_reason.as_deref(), Some("end_turn"));
                    turn_completed = true;
                }
                Ok(AgentEvent::Error { message, .. }) => return Err(message.into()),
                Ok(_) => {}
                Err(_) => thread::sleep(Duration::from_millis(15)),
            }
        }
        assert!(plan_seen, "Claude did not stream a plan");
        assert!(turn_completed, "Claude did not complete the turn");
        Ok(())
    }
}
