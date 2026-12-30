//! Multi-session coordinator (`AgentHub`) allowing parallel agents across providers.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;

use async_channel::{Receiver, Sender};

mod cwd;
#[cfg(any(test, feature = "test-support"))]
mod scripted;

pub use cwd::CwdRestore;
#[cfg(any(test, feature = "test-support"))]
pub use scripted::ScriptedAgents;

use crate::protocol::acp::run_acp_session;
use crate::protocol::codex::run_codex_session;
use crate::protocol::jsonrpc::StopScope;
use crate::protocol::leftover::LeftoverGroups;
use crate::protocol::owner::ProcessOwner;
use crate::quota::{QuotaProbeSpec, apply_cached_quota_report, probe_detached};
use crate::{
    AccountProfile, AgentError, AgentEvent, ApprovalMode, ContextAttachment, LocalSessionId,
    ProviderId, UsageSnapshot,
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
    /// Adds a user message to the running turn without stopping it. Answered with
    /// [`AgentEvent::SteerFinished`].
    SteerPrompt {
        /// Queue ID echoed in [`AgentEvent::SteerFinished`].
        prompt_id: u64,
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
    /// Updates the chat's approval mode; Claude Code switches its own permission mode to match
    /// (see [`crate::claude_mode`]). Codex stops working in Ask when its own reviewer decides.
    /// Other agents ignore it.
    SetApprovalMode(ApprovalMode),
    /// Cancels the currently streaming turn.
    CancelTurn,
    /// Stops one background task without cancelling the current turn.
    StopBackgroundTask {
        /// Task ID from [`crate::BackgroundTask::id`].
        task_id: String,
    },
    /// Rewinds the Codex thread before applying a confirmed file preview.
    Rewind {
        /// Confirmed preview.
        plan: crate::RewindPlan,
        /// Completion reply.
        result: Sender<Result<crate::RewindPlan, AgentError>>,
    },
    /// Re-fetches live quota/usage telemetry.
    RefreshUsage,
    /// Gracefully terminates the subprocess and stops the session thread.
    Close,
}

#[derive(Debug)]
struct LiveSession {
    cmd_tx: Sender<SessionCommand>,
    /// Stops the session's agent even while its thread is blocked starting it.
    processes: ProcessOwner,
}

/// Access granted for the entire session, including follow-up prompts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionAccess {
    /// Normal chat with the workspace approval policy.
    Interactive,
    /// Creso Pilot or routine with full access and no user interaction.
    Unattended,
    /// Delegated search or review. Never grant write access.
    ReadOnly,
}

impl SessionAccess {
    /// Access for a normal chat or a full-auto run.
    pub const fn for_chat(full_auto: bool) -> Self {
        if full_auto {
            Self::Unattended
        } else {
            Self::Interactive
        }
    }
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
    /// Session-wide access restrictions take precedence over the chat approval policy.
    pub access: SessionAccess,
    /// Extra environment variables for the agent process (e.g. a shared `CARGO_TARGET_DIR`).
    pub extra_env: Vec<(String, String)>,
    /// Recreates `cwd` when it was removed (e.g. a finished Creso Pilot worktree).
    pub restore_cwd: Option<CwdRestore>,
    /// MCP servers the agent starts for this session; ignored by oneshot sessions.
    pub mcp_servers: Vec<crate::McpServer>,
    /// Extra system instructions (CresoEdit's delegation guidance, and the user's global
    /// `AGENTS.md` once the session starts): appended to Claude's system prompt and Codex's
    /// developer instructions; other providers get it with the first message of a new session.
    pub system_instructions: Option<String>,
    /// Whether the client asks the agent for next-message suggestions after a turn.
    pub prompt_suggestions: bool,
}

/// Prompt that starts the work on an approved plan once the planning turn has ended.
pub const PLAN_CONTINUE_PROMPT: &str = "The plan was approved. Continue executing it now toward completing the user's original request.";

impl SessionLaunchSpec {
    /// Builds a launch spec for a new interactive session using workspace/profile defaults.
    pub fn interactive(
        provider: ProviderId,
        binary: PathBuf,
        profile: Option<AccountProfile>,
        cwd: PathBuf,
        requested_model: Option<String>,
        profiles: &crate::AgentProfilesConfig,
    ) -> Self {
        let initial_model = requested_model
            .filter(|model| !model.trim().is_empty())
            .or_else(|| {
                profiles
                    .preferred_model_for_workspace(&cwd, provider)
                    .map(ToOwned::to_owned)
            });
        let initial_config = profiles.preferred_config_for_workspace(&cwd, provider);
        let approval_mode = profiles.approval_mode_for_workspace(&cwd);
        Self {
            provider,
            binary,
            profile,
            cwd,
            resume_remote_id: None,
            initial_model,
            initial_config,
            approval_mode,
            codex_network_access: profiles.codex_network_access,
            oneshot_text: false,
            access: SessionAccess::Interactive,
            extra_env: Vec::new(),
            restore_cwd: None,
            mcp_servers: Vec::new(),
            system_instructions: None,
            prompt_suggestions: false,
        }
    }
}

/// Pure-Rust coordinator managing any number of concurrent agent subprocesses.
#[derive(Debug)]
pub struct AgentHub {
    next_id: AtomicU64,
    sessions: BTreeMap<LocalSessionId, LiveSession>,
    /// Process groups of closed sessions whose helpers quitting still stops.
    leftovers: LeftoverGroups,
    /// The user's global `AGENTS.md`, read by every session that starts.
    global_instructions: Option<PathBuf>,
    event_tx: Sender<AgentEvent>,
    event_rx: Receiver<AgentEvent>,
    #[cfg(any(test, feature = "test-support"))]
    scripted: Option<ScriptedAgents>,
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
            leftovers: LeftoverGroups::default(),
            global_instructions: None,
            event_tx,
            event_rx,
            #[cfg(any(test, feature = "test-support"))]
            scripted: None,
        }
    }

    /// Gives every session started from now on (except oneshot turns) the instructions in the
    /// file at `path`. The file may be missing.
    #[must_use]
    pub fn with_global_instructions(mut self, path: PathBuf) -> Self {
        self.global_instructions = Some(path);
        self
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
    /// Returns [`AgentError::Io`] if the worker thread cannot be spawned or
    /// [`AgentError::Unsupported`] if the requested access cannot be enforced.
    pub fn spawn_session(
        &mut self,
        mut spec: SessionLaunchSpec,
    ) -> Result<LocalSessionId, AgentError> {
        if spec.access == SessionAccess::ReadOnly && !spec.provider.supports_read_only() {
            return Err(AgentError::Unsupported(format!(
                "{} cannot run read-only",
                spec.provider
            )));
        }
        let local_id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (cmd_tx, cmd_rx) = async_channel::unbounded();
        let event_tx = self.event_tx.clone();
        let provider = spec.provider;
        let processes = ProcessOwner::default();
        let owner = processes.clone();
        let global_instructions = self.global_instructions.clone();

        #[cfg(any(test, feature = "test-support"))]
        if let Some(agents) = &self.scripted {
            agents.start(local_id, spec, cmd_rx)?;
            self.sessions
                .insert(local_id, LiveSession { cmd_tx, processes });
            return Ok(local_id);
        }

        thread::Builder::new()
            .name(format!("creso-agent-{}-{local_id}", provider.as_str()))
            .spawn(move || {
                if let Err(message) = cwd::ensure_cwd(&spec.cwd, spec.restore_cwd.as_ref()) {
                    let _ = event_tx.send_blocking(AgentEvent::Error { local_id, message });
                    let _ = event_tx.send_blocking(AgentEvent::Exited {
                        local_id,
                        exit_code: None,
                    });
                    return;
                }
                if let Some(path) = global_instructions {
                    crate::global_instructions::add_to(&mut spec, &path);
                }
                run_provider_session(provider, local_id, &spec, &owner, &cmd_rx, &event_tx);
            })?;

        self.sessions
            .insert(local_id, LiveSession { cmd_tx, processes });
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

    /// Steers a user prompt into the turn that is running on a live session. The session answers
    /// with [`AgentEvent::SteerFinished`] carrying `prompt_id`.
    ///
    /// # Errors
    ///
    /// Returns [`AgentError::UnknownSession`] or [`AgentError::ProcessExited`].
    pub fn steer_prompt(
        &self,
        local_id: LocalSessionId,
        prompt_id: u64,
        prompt: String,
        attachments: Vec<ContextAttachment>,
    ) -> Result<(), AgentError> {
        self.send_command(
            local_id,
            SessionCommand::SteerPrompt {
                prompt_id,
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

    /// Tells a live session that its approval mode changed (see
    /// [`SessionCommand::SetApprovalMode`]).
    ///
    /// # Errors
    ///
    /// Returns [`AgentError::UnknownSession`] or [`AgentError::ProcessExited`].
    pub fn set_approval_mode(
        &self,
        local_id: LocalSessionId,
        mode: ApprovalMode,
    ) -> Result<(), AgentError> {
        self.send_command(local_id, SessionCommand::SetApprovalMode(mode))
    }

    /// Requests cancellation of an in-flight turn.
    ///
    /// # Errors
    ///
    /// Returns [`AgentError::UnknownSession`] or [`AgentError::ProcessExited`].
    pub fn cancel_turn(&self, local_id: LocalSessionId) -> Result<(), AgentError> {
        self.send_command(local_id, SessionCommand::CancelTurn)
    }

    /// Asks the agent to stop one of its background tasks.
    ///
    /// # Errors
    ///
    /// Returns [`AgentError::UnknownSession`] or [`AgentError::ProcessExited`].
    pub fn stop_background_task(
        &self,
        local_id: LocalSessionId,
        task_id: String,
    ) -> Result<(), AgentError> {
        self.send_command(local_id, SessionCommand::StopBackgroundTask { task_id })
    }

    /// Triggers a refresh of usage/rate limits on a live session.
    ///
    /// # Errors
    ///
    /// Returns [`AgentError::UnknownSession`] or [`AgentError::ProcessExited`].
    pub fn refresh_usage(&self, local_id: LocalSessionId) -> Result<(), AgentError> {
        self.send_command(local_id, SessionCommand::RefreshUsage)
    }

    /// Seeds `usage` from the process-wide quota cache for `(provider, profile)` without I/O.
    ///
    /// Returns the cached account label when available.
    pub fn apply_cached_quota(
        provider: ProviderId,
        profile: Option<&AccountProfile>,
        usage: &mut UsageSnapshot,
    ) -> Option<String> {
        apply_cached_quota_report(provider, profile, usage)
    }

    /// Probes account quota off-thread for a parked or restored ACP session without spawning its CLI.
    ///
    /// Reuses the process-wide quota cache (respecting TTL and HTTP 429 backoff) and emits
    /// [`AgentEvent::AccountUpdated`] or [`AgentEvent::UsageUpdated`] for `local_id` when ready.
    pub fn probe_quota_async(
        &self,
        local_id: LocalSessionId,
        spec: QuotaProbeSpec,
        base_usage: UsageSnapshot,
        force: bool,
    ) {
        #[cfg(any(test, feature = "test-support"))]
        if let Some(agents) = &self.scripted {
            agents.note_probe(local_id);
            return;
        }
        probe_detached(local_id, spec, base_usage, self.event_tx.clone(), force);
    }

    /// Closes a single live session and kills its agent.
    ///
    /// Does not wait for anything, also not for an agent that is still starting or restoring
    /// the chat; such a session reports no failure for its killed agent. Processes the agent
    /// started keep running, as they would after it exits on its own, until
    /// [`Self::shutdown_all`] stops them.
    pub fn close_session(&mut self, local_id: LocalSessionId) {
        self.close(local_id, StopScope::Agent);
    }

    /// Kills every agent subprocess together with the helpers it started for its session
    /// (called on quit), also the helpers of chats closed or parked earlier. Shared services
    /// that detached from their agent keep running.
    pub fn shutdown_all(&mut self) {
        let ids: Vec<LocalSessionId> = self.sessions.keys().copied().collect();
        for id in ids {
            self.close(id, StopScope::AgentAndHelpers);
        }
        self.leftovers.kill_all();
    }

    fn close(&mut self, local_id: LocalSessionId, scope: StopScope) {
        if let Some(live) = self.sessions.remove(&local_id) {
            let _ = live.cmd_tx.send_blocking(SessionCommand::Close);
            // Also agents of this session that ended earlier may have left helpers behind.
            let groups = live.processes.stop(scope);
            self.leftovers.remember(groups);
        }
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
        // Said here, because callers without a place for a message go on without the command.
        self.sessions
            .get(&local_id)
            .ok_or(AgentError::UnknownSession(local_id))
            .and_then(|live| {
                live.cmd_tx
                    .send_blocking(cmd)
                    .map_err(|_| AgentError::ProcessExited(format!("session #{local_id}")))
            })
            .inspect_err(|err| tracing::warn!(%err, "An agent did not get a command"))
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

/// Runs the session's protocol loop until the session ends.
fn run_provider_session(
    provider: ProviderId,
    local_id: LocalSessionId,
    spec: &SessionLaunchSpec,
    owner: &ProcessOwner,
    cmd_rx: &Receiver<SessionCommand>,
    event_tx: &Sender<AgentEvent>,
) {
    match provider {
        ProviderId::Antigravity
        | ProviderId::Cursor
        | ProviderId::Claude
        | ProviderId::OpenCode
        | ProviderId::Pi
        | ProviderId::Copilot
        | ProviderId::Qwen
        | ProviderId::Grok => run_acp_session(local_id, spec, owner, cmd_rx, event_tx),
        ProviderId::Codex => run_codex_session(local_id, spec, owner, cmd_rx, event_tx),
    }
}

#[cfg(test)]
mod tests;
