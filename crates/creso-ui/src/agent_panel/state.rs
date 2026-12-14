//! GPUI-independent agent session state and transitions.

mod dormant_choice;
mod queue;
mod session_switch;
mod steering;

pub(crate) use dormant_choice::DormantChoice;
pub(crate) use steering::SteeredTurn;

use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use creso_agents::{
    AccountProfile, AgentCommand, AgentPlan, AgentRunState, BackgroundWork, ChatMessage,
    ChatMessageRole, ConfigOption, ContextAttachment, LocalSessionId, ModelInfo,
    PendingUsageLimitContinue, PermissionRequest, PlanDecision, PromptQueue, ProviderId,
    QueuedPrompt, ScheduledPromptQueue, StoredChat, StoredPromptQueue, ToolCallStatus,
    UsageSnapshot, collect_chat_edited_files,
};

use crate::agent_registry::open_order::now_epoch_ms;

/// Tracks the handoff between Cursor plan approval and the execution turn.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PlanHandoff {
    None,
    TurnEndedWhilePending,
    ContinueAfterAccept,
}

/// Live data for one agent session.
#[expect(
    clippy::struct_excessive_bools,
    reason = "session flags are independent lifecycle bits, not a packed mode enum"
)]
pub(crate) struct AgentSessionState {
    pub(crate) local_id: LocalSessionId,
    pub(crate) chat_id: String,
    pub(crate) target: Option<crate::agent_registry::targets::Target>,
    pub(crate) cwd: PathBuf,
    pub(crate) provider: ProviderId,
    pub(crate) profile_id: Option<String>,
    pub(crate) profile_label: String,
    pub(crate) account_label: Option<String>,
    pub(crate) remote_session_id: Option<String>,
    /// Session the chat used before a fresh one replaced it, kept so it stays reachable.
    pub(crate) previous_remote_session_id: Option<String>,
    pub(crate) hub_connected: bool,
    pub(crate) title: String,
    /// User renamed this chat; ignore subsequent provider title updates.
    pub(crate) title_locked: bool,
    pub(crate) run_state: AgentRunState,
    pub(crate) selected_model: Option<String>,
    pub(crate) models: Vec<ModelInfo>,
    pub(crate) config_options: Vec<ConfigOption>,
    /// Slash commands the agent advertised in the provider's order; `None` until it reports any.
    pub(crate) commands: Option<Arc<[AgentCommand]>>,
    pub(crate) usage: UsageSnapshot,
    pub(crate) messages: Vec<Arc<ChatMessage>>,
    next_message_id: u64,
    pub(crate) pending_permission: Option<PermissionRequest>,
    /// Blocking Cursor plan awaiting accept / reject (`cursor/create_plan`).
    pub(crate) pending_plan: Option<AgentPlan>,
    pub(crate) plan_handoff: PlanHandoff,
    pub(crate) attachments: Vec<ContextAttachment>,
    pub(crate) pending_image_pastes: HashSet<u64>,
    pub(crate) supports_images: Option<bool>,
    /// The CLI takes queued messages into a running turn.
    pub(crate) supports_steering: bool,
    pub(crate) prompt_queue: PromptQueue,
    /// Queued prompts steered into the running turn, waiting for the agent's answer.
    pub(crate) pending_steers: Vec<QueuedPrompt>,
    /// Set once a message was steered into the running turn.
    pub(crate) steered_turn: Option<SteeredTurn>,
    /// Prompts waiting for a wall-clock send time, saved with the chat.
    pub(crate) scheduled_prompts: ScheduledPromptQueue,
    /// Automatic `continue` waiting for a known usage-limit reset while CresoEdit runs.
    pub(crate) usage_limit_continue: Option<PendingUsageLimitContinue>,
    pub(crate) send_now: Option<u64>,
    pub(crate) text_needs_break: bool,
    pub(crate) turn_started_at: Option<Instant>,
    pub(crate) last_turn_duration: Option<Duration>,
    pub(crate) last_error: Option<String>,
    /// Hidden one-shot session (e.g. AI commit message) — not shown in the dock/archive.
    pub(crate) ephemeral: bool,
    /// Owning window ID (`WindowId::as_u64()`) for ephemeral sessions like AI commit generation.
    pub(crate) owner_window_id: Option<u64>,
    /// True while a Codex rewind RPC + file restore is actively in flight.
    pub(crate) rewinding: bool,
    /// Next outbound prompt should seed the new CLI session with the local transcript.
    pub(crate) needs_history_handoff: bool,
    /// Unattended chat (Creso Pilot): approvals are granted and plans accepted automatically.
    pub(crate) full_auto: bool,
    /// The run's opening prompt, removable by id if stopped before connection.
    pub(crate) automatic_prompt: Option<u64>,
    /// Extra environment for the CLI of an unattended chat (kept for reconnects).
    pub(crate) run_env: Vec<(String, String)>,
    /// Background tasks and a scheduled wake-up that need the CLI process to stay alive.
    pub(crate) background: BackgroundWork,
    /// Message ID of the notice that says why the running agent-started turn began.
    pub(crate) autonomous_notice: Option<u64>,
    /// When the chat was started or restored from the archive; orders the sidebar newest first.
    pub(crate) opened_at_ms: u64,
    /// Extension MCP servers this session was started with.
    pub(crate) mcp: crate::extension_mcp::SessionMcp,
    /// The enabled MCP servers changed since this session started.
    pub(crate) mcp_changed: bool,
}

impl AgentSessionState {
    /// Prompt set to dispatch when the background CLI connection is ready.
    pub(crate) fn connecting_prompt(&self) -> Option<&QueuedPrompt> {
        if self.run_state != AgentRunState::Connecting || !self.hub_connected {
            return None;
        }
        self.next_queued_prompt()
    }

    /// Queues a prompt typed while the agent is busy and clears the composer attachments.
    /// Returns `true` when this is the first prompt waiting for the connection.
    pub(crate) fn queue_user_prompt(
        &mut self,
        prompt: String,
        attachments: Vec<ContextAttachment>,
        run_state: AgentRunState,
    ) -> bool {
        let first_while_connecting =
            run_state == AgentRunState::Connecting && self.prompt_queue.is_empty();
        self.attachments.clear();
        self.prompt_queue.enqueue(prompt, attachments);
        tracing::info!(
            chat_id = %self.chat_id,
            queued = self.prompt_queue.len(),
            "Queued agent prompt"
        );
        first_while_connecting
    }

    /// Whether this chat has anything worth writing to the chat store.
    pub(crate) fn has_persistable_content(&self) -> bool {
        !self.messages.is_empty()
            || !self.prompt_queue.is_empty()
            || !self.scheduled_prompts.is_empty()
    }

    pub(crate) fn next_queued_prompt(&self) -> Option<&QueuedPrompt> {
        self.prompt_queue
            .iter()
            .find(|item| self.send_now.is_none_or(|id| id == item.id))
    }

    pub(crate) fn new(
        local_id: LocalSessionId,
        chat_id: String,
        cwd: PathBuf,
        provider: ProviderId,
        profile: Option<&AccountProfile>,
        initial_model: Option<String>,
        title: String,
    ) -> Self {
        let mut usage = UsageSnapshot::default();
        let cached_account =
            creso_agents::AgentHub::apply_cached_quota(provider, profile, &mut usage);
        Self {
            local_id,
            chat_id,
            target: None,
            cwd,
            provider,
            profile_id: profile.map(|p| p.id.clone()),
            profile_label: profile.map_or_else(|| String::from("Default"), |p| p.label.clone()),
            account_label: profile
                .and_then(|p| p.account_hint.clone())
                .or(cached_account),
            remote_session_id: None,
            previous_remote_session_id: None,
            hub_connected: true,
            title,
            title_locked: false,
            run_state: AgentRunState::Connecting,
            selected_model: initial_model,
            models: Vec::new(),
            config_options: Vec::new(),
            commands: None,
            usage,
            messages: Vec::new(),
            next_message_id: 1,
            pending_permission: None,
            pending_plan: None,
            plan_handoff: PlanHandoff::None,
            attachments: Vec::new(),
            pending_image_pastes: HashSet::new(),
            supports_images: None,
            supports_steering: false,
            prompt_queue: PromptQueue::default(),
            pending_steers: Vec::new(),
            steered_turn: None,
            scheduled_prompts: ScheduledPromptQueue::default(),
            usage_limit_continue: None,
            send_now: None,
            text_needs_break: false,
            turn_started_at: Some(Instant::now()),
            last_turn_duration: None,
            last_error: None,
            ephemeral: false,
            owner_window_id: None,
            rewinding: false,
            needs_history_handoff: false,
            full_auto: false,
            automatic_prompt: None,
            run_env: Vec::new(),
            background: BackgroundWork::default(),
            autonomous_notice: None,
            opened_at_ms: now_epoch_ms(),
            mcp: crate::extension_mcp::SessionMcp::default(),
            mcp_changed: false,
        }
    }

    pub(crate) fn from_stored(
        local_id: LocalSessionId,
        stored: StoredChat,
        hub_connected: bool,
    ) -> Self {
        let next_id = stored
            .messages
            .iter()
            .map(|m| m.id)
            .max()
            .unwrap_or(0)
            .saturating_add(1);
        let remote_session_id = stored
            .remote_session_id
            .filter(|id| !id.trim().is_empty() && id != "default" && id != "default-thread");
        Self {
            local_id,
            chat_id: stored.id,
            target: stored
                .target
                .map(crate::agent_registry::targets::Target::unavailable),
            cwd: stored.cwd,
            provider: stored.provider,
            profile_id: stored.profile_id,
            profile_label: stored.profile_label,
            account_label: stored.account_label,
            remote_session_id,
            previous_remote_session_id: stored.previous_remote_session_id,
            hub_connected,
            title: stored.title,
            title_locked: stored.title_locked,
            run_state: if hub_connected {
                AgentRunState::Connecting
            } else {
                AgentRunState::Idle
            },
            selected_model: stored.model_id,
            models: Vec::new(),
            config_options: Vec::new(),
            commands: None,
            usage: stored.usage,
            messages: stored.messages,
            next_message_id: next_id,
            pending_permission: None,
            pending_plan: None,
            plan_handoff: PlanHandoff::None,
            attachments: Vec::new(),
            pending_image_pastes: HashSet::new(),
            supports_images: None,
            supports_steering: false,
            prompt_queue: PromptQueue::from_prompts(stored.queue.prompts),
            pending_steers: Vec::new(),
            steered_turn: None,
            scheduled_prompts: ScheduledPromptQueue::from_prompts(stored.queue.scheduled),
            usage_limit_continue: None,
            send_now: None,
            text_needs_break: false,
            turn_started_at: hub_connected.then(Instant::now),
            last_turn_duration: None,
            last_error: None,
            ephemeral: false,
            owner_window_id: None,
            rewinding: false,
            needs_history_handoff: stored.needs_history_handoff,
            full_auto: false,
            automatic_prompt: None,
            run_env: Vec::new(),
            background: BackgroundWork::default(),
            autonomous_notice: None,
            opened_at_ms: stored.opened_at_ms,
            mcp: crate::extension_mcp::SessionMcp::default(),
            mcp_changed: false,
        }
    }

    /// Records the MCP servers a new connection of this chat started with.
    pub(crate) fn set_mcp(&mut self, mcp: crate::extension_mcp::SessionMcp) {
        self.mcp = mcp;
        self.mcp_changed = false;
    }

    pub(crate) fn apply_profile(&mut self, profile: Option<&AccountProfile>) {
        let profile_id = profile.map(|p| p.id.clone());
        if self.profile_id != profile_id {
            self.account_label = profile.and_then(|p| p.account_hint.clone());
            self.usage = UsageSnapshot::default();
        }
        self.profile_id = profile_id;
        if let Some(profile) = profile {
            self.profile_label.clone_from(&profile.label);
        }
    }

    /// Deduplicated workspace-relative file paths edited during this chat.
    #[must_use]
    pub(crate) fn edited_files(&self) -> Vec<PathBuf> {
        collect_chat_edited_files(
            self.messages.iter().map(Arc::as_ref),
            self.target
                .as_ref()
                .map_or(self.cwd.as_path(), |t| t.path_root()),
        )
    }

    /// Rebinds this chat UI to a freshly spawned hub session under a different account.
    pub(crate) fn adopt_switched_account(
        &mut self,
        live_id: LocalSessionId,
        profile: &AccountProfile,
    ) {
        self.local_id = live_id;
        self.apply_profile(Some(profile));
        self.reset_for_fresh_session();
        self.hub_connected = true;
        self.run_state = AgentRunState::Connecting;
        self.turn_started_at = Some(Instant::now());
    }

    /// Keeps the profile change after a failed reconnect so the next retry uses the new account.
    pub(crate) fn mark_account_switch_failed(&mut self, profile: &AccountProfile, err: &str) {
        self.apply_profile(Some(profile));
        self.forget_remote_session();
        self.hub_connected = false;
        self.needs_history_handoff = self.has_handoff_history();
        self.last_error = Some(format!(
            "Failed to reconnect under “{}”: {err}",
            profile.label
        ));
        self.usage_limit_continue = None;
        self.run_state = AgentRunState::Error;
    }

    pub(crate) fn finish_plan_review(
        &mut self,
        request_id: &str,
        decision: PlanDecision,
        now: Instant,
    ) -> bool {
        if let Some(message) = self.messages.iter_mut().rfind(|message| {
            message
                .plan
                .as_ref()
                .is_some_and(|plan| plan.request_id == request_id)
        }) && let Some(plan) = Arc::make_mut(message).plan.as_mut()
        {
            plan.decision = decision;
        }

        self.pending_plan = None;
        let turn_ended = self.plan_handoff == PlanHandoff::TurnEndedWhilePending;
        let accepted = decision == PlanDecision::Accepted;
        self.plan_handoff = if accepted {
            PlanHandoff::ContinueAfterAccept
        } else {
            PlanHandoff::None
        };
        if turn_ended {
            self.run_state = AgentRunState::Idle;
            self.turn_started_at = None;
        } else {
            self.run_state = AgentRunState::Working;
            self.turn_started_at = Some(now);
        }
        accepted && turn_ended
    }

    pub(crate) fn take_plan_continue(&mut self) -> bool {
        if self.plan_handoff != PlanHandoff::ContinueAfterAccept
            || self.run_state.is_busy()
            || !self.hub_connected
            || self.pending_plan.is_some()
        {
            return false;
        }
        self.plan_handoff = PlanHandoff::None;
        true
    }

    /// Looks up a plan by ACP request id (pending first, then message history).
    pub(super) fn find_plan(&self, request_id: &str) -> Option<&AgentPlan> {
        if let Some(plan) = self.pending_plan.as_ref()
            && plan.request_id == request_id
        {
            return Some(plan);
        }
        self.messages
            .iter()
            .rev()
            .find_map(|msg| msg.plan.as_ref().filter(|p| p.request_id == request_id))
    }

    pub(crate) fn to_stored_chat(&self, archived: bool) -> StoredChat {
        let messages = self
            .messages
            .iter()
            .cloned()
            .map(|mut msg| {
                if msg.is_streaming {
                    Arc::make_mut(&mut msg).is_streaming = false;
                }
                msg
            })
            .collect();
        StoredChat {
            id: self.chat_id.clone(),
            provider: self.provider,
            profile_id: self.profile_id.clone(),
            profile_label: self.profile_label.clone(),
            account_label: self.account_label.clone(),
            remote_session_id: self.remote_session_id.clone(),
            previous_remote_session_id: self.previous_remote_session_id.clone(),
            model_id: self.selected_model.clone(),
            title: self.title.clone(),
            title_locked: self.title_locked,
            target: self.target.as_ref().map(|t| t.binding.clone()),
            cwd: self.cwd.clone(),
            messages,
            usage: self.usage.clone(),
            archived,
            needs_history_handoff: self.needs_history_handoff,
            queue: StoredPromptQueue {
                // A steer the agent has not answered yet is saved as queued, so it is never lost.
                prompts: self
                    .pending_steers
                    .iter()
                    .chain(self.prompt_queue.iter())
                    .cloned()
                    .collect(),
                scheduled: self.scheduled_prompts.iter().cloned().collect(),
                // A busy chat drains its queue after the turn; an idle one with prompts is paused.
                resume: !(self.prompt_queue.is_empty() && self.pending_steers.is_empty())
                    && self.run_state.is_busy(),
            },
            updated_at_secs: 0,
            opened_at_ms: self.opened_at_ms,
        }
    }

    pub(super) fn sync_selected_model_from_options(&mut self) {
        if let Some(opt) = self.config_options.iter().find(|opt| opt.is_model_option())
            && !opt.current_value.trim().is_empty()
        {
            self.selected_model = Some(opt.current_value.clone());
        }
    }

    /// Thought/effort values currently active on this chat (keeps reconnect from resetting them).
    pub(crate) fn thought_config_overrides(&self) -> BTreeMap<String, String> {
        self.config_options
            .iter()
            .filter(|opt| opt.is_thought_option())
            .filter(|opt| !opt.current_value.trim().is_empty())
            .map(|opt| (opt.id.clone(), opt.current_value.clone()))
            .collect()
    }

    /// True when the session has no conversation content yet (misclick / abandoned empty tab).
    pub(crate) fn is_unused(&self) -> bool {
        self.messages.is_empty()
            && self.attachments.is_empty()
            && self.prompt_queue.is_empty()
            && self.pending_permission.is_none()
            && self.pending_plan.is_none()
            && self.pending_image_pastes.is_empty()
    }

    /// Idle connected sessions can drop their CLI subprocess without losing chat history.
    ///
    /// Busy turns and active rewinds keep the process so parallel agents and approvals stay alive.
    /// So do running background tasks and a pending wake-up: the CLI runs and times them.
    pub(crate) fn can_park_subprocess(&self) -> bool {
        self.hub_connected
            && !self.run_state.is_busy()
            && !self.rewinding
            && !self.background.keeps_alive(SystemTime::now())
    }

    /// Idle, but the agent still runs background tasks or waits for a wake-up.
    pub(crate) fn has_background_work(&self) -> bool {
        self.run_state == AgentRunState::Idle && self.background.keeps_alive(SystemTime::now())
    }

    /// True when a finished turn can be automatically parked with zero data loss on resume.
    pub(crate) fn can_auto_park_after_turn(&self) -> bool {
        self.can_park_subprocess()
            && !self.ephemeral
            && self.pending_permission.is_none()
            && self.pending_plan.is_none()
            && self.prompt_queue.is_empty()
            && self.remote_session_id.is_some()
    }

    /// An archived chat shown for reading: it offers no actions that change the chat.
    pub(crate) const fn is_read_only(&self) -> bool {
        self.local_id == super::archive_preview::ARCHIVE_PREVIEW_ID
    }

    /// True when a user message in this Codex session has a valid checkpoint for rewinding.
    pub(crate) fn can_rewind(&self, message: &ChatMessage) -> bool {
        self.target.is_none()
            && !self.is_read_only()
            && self.provider == ProviderId::Codex
            && message.role == ChatMessageRole::User
            && self.remote_session_id.as_deref().is_some_and(|thread| {
                message
                    .checkpoint
                    .as_ref()
                    .is_some_and(|checkpoint| checkpoint.belongs_to(thread))
            })
    }

    /// Marks the UI session as dormant after its hub subprocess has been closed.
    pub(crate) fn mark_parked(&mut self) {
        self.hub_connected = false;
        self.turn_started_at = None;
        // The CLI process took its background work and wake-up timer with it.
        self.background.clear();
        self.requeue_pending_steers();
        if self.run_state != AgentRunState::Error {
            self.run_state = AgentRunState::Idle;
        }
    }

    pub(crate) fn push_message(
        &mut self,
        role: ChatMessageRole,
        text: String,
        attachments: Vec<ContextAttachment>,
        streaming: bool,
    ) -> &mut ChatMessage {
        let id = self.next_message_id;
        self.next_message_id = self.next_message_id.saturating_add(1);
        Arc::make_mut(self.messages.push_mut(Arc::new(ChatMessage {
            id,
            role,
            text,
            thinking: String::new(),
            tool_calls: Vec::new(),
            context_chips: attachments,
            checkpoint: None,
            plan: None,
            is_streaming: streaming,
        })))
    }

    pub(super) fn ensure_streaming_assistant(&mut self) -> Option<&mut ChatMessage> {
        let needs_new = self
            .messages
            .last()
            .is_none_or(|msg| msg.role != ChatMessageRole::Assistant || !msg.is_streaming);
        if needs_new {
            self.text_needs_break = false;
            return Some(self.push_message(
                ChatMessageRole::Assistant,
                String::new(),
                Vec::new(),
                true,
            ));
        }
        self.last_message_mut()
    }

    pub(super) fn last_message_mut(&mut self) -> Option<&mut ChatMessage> {
        self.messages.last_mut().map(Arc::make_mut)
    }

    pub(super) fn message_text(&self, id: u64) -> Option<&str> {
        self.messages
            .iter()
            .find(|message| message.id == id)
            .map(|message| message.text.as_str())
    }

    pub(crate) fn activity_label(&self) -> &str {
        if self.usage_limit_continue.is_some() {
            return "Waiting for usage limit reset";
        }
        match self.run_state {
            AgentRunState::Idle if self.has_background_work() => "Running in background",
            AgentRunState::Idle => "Ready",
            AgentRunState::Connecting => "Connecting…",
            AgentRunState::WaitingForApproval => "Waiting for approval",
            AgentRunState::Error => "Error",
            AgentRunState::Working => {
                if let Some(message) = self.messages.last().filter(|m| m.is_streaming) {
                    if let Some(tool) = message.tool_calls.iter().rev().find(|tool| {
                        matches!(
                            tool.status,
                            ToolCallStatus::Pending | ToolCallStatus::Running
                        )
                    }) {
                        return [&tool.summary, &tool.name]
                            .into_iter()
                            .find(|label| !label.trim().is_empty())
                            .map_or("Running a tool…", String::as_str);
                    }
                    if !message.text.is_empty() && !self.text_needs_break {
                        return "Writing reply…";
                    }
                    if !message.thinking.is_empty() {
                        return "Thinking…";
                    }
                }
                "Working…"
            }
        }
    }

    /// Formats the live working elapsed timer (e.g. `0:14`) or last completed duration (`14s`).
    pub(super) fn elapsed_label(&self) -> Option<String> {
        if matches!(
            self.run_state,
            AgentRunState::Working | AgentRunState::Connecting | AgentRunState::WaitingForApproval
        ) && let Some(started) = self.turn_started_at
        {
            return Some(format_elapsed(started.elapsed()));
        }
        self.last_turn_duration.map(format_elapsed)
    }

    /// Returns the currently selected model label for display in headers.
    pub(super) fn active_model_label(&self) -> Option<&str> {
        let opt = self
            .config_options
            .iter()
            .find(|opt| opt.is_model_option())?;
        opt.choices
            .iter()
            .find(|choice| choice.value == opt.current_value)
            .map(|choice| choice.label.as_str())
            .or(Some(opt.current_value.as_str()))
    }
}

pub(super) fn format_elapsed(dur: Duration) -> String {
    let secs = dur.as_secs();
    if secs >= 60 {
        format!("{}:{:02}", secs / 60, secs % 60)
    } else {
        format!("{secs}s")
    }
}

/// Validated inputs for reconnecting an existing chat under a different account profile.
pub(super) struct SessionAccountSwitchPrep {
    pub(super) provider: ProviderId,
    pub(super) profile: AccountProfile,
    pub(super) binary: PathBuf,
    pub(super) cwd: PathBuf,
    pub(super) initial_model: Option<String>,
    pub(super) initial_config: BTreeMap<String, String>,
    pub(super) was_connected: bool,
}

/// Live progress and log lines for an in-app CLI install, update, or login task.
#[derive(Debug, Clone, Default)]
pub(crate) struct CliTaskProgress {
    pub(crate) running: bool,
    pub(crate) action_label: String,
    pub(crate) logs: Vec<String>,
    pub(crate) last_result: Option<(bool, String)>,
    pub(crate) login_profile_id: Option<String>,
}

/// Controls side effects of `SpeechEvent::Cancelled`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum SpeechCancelMode {
    /// Restore the pre-dictation prompt and show a status message (Discard button).
    #[default]
    RestorePrompt,
    /// Prompt text was already taken for send/queue; just release the microphone.
    KeepForSend,
}

#[cfg(test)]
mod tests;
