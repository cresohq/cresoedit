//! GPUI-independent agent session state and transitions.

pub(crate) mod alone;
mod answer;
pub mod handoff_files;
mod message_log;
mod model_restart;
mod queue;
pub(crate) mod sending;
mod session_switch;
pub(crate) mod setup;
mod steering;

pub use creso_chats_client::chat::{Activity, ChatInfo, DormantChoice, Step};
pub use creso_chats_client::clis::CliTaskProgress;
pub use message_log::MessageLog;
pub use model_restart::ModelRestart;
pub use steering::SteeredTurn;

use crate::revision::Revision;
use crate::words::{ChatError, ChatText};
use std::ops::{Deref, DerefMut};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use creso_agents::chat_files::SavedChat;
use creso_agents::{
    AccountProfile, AgentPlan, AgentRunState, BackgroundWork, ChatMessage, ChatMessageRole,
    ContextAttachment, ImportedFrom, LocalSessionId, PlanDecision, PromptQueue, ProviderId,
    ScheduledPromptQueue, StoredChat, StoredPromptQueue, UsageSnapshot, collect_chat_edited_files,
};
use creso_core::clock::unix_millis;

/// Reserved local session ID for the archived-chat preview.
pub const ARCHIVE_PREVIEW_ID: LocalSessionId = u64::MAX;

/// A plan that was rejected with a reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RejectedPlan {
    pub request_id: String,
    pub reason: String,
}

/// Tracks the handoff between Cursor plan approval and the execution turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanHandoff {
    None,
    TurnEndedWhilePending,
    ContinueAfterAccept,
}

/// Whether this chat accepts a late next-message suggestion for the turn that just finished.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum SuggestionWindow {
    #[default]
    Closed,
    /// The turn ended at this time.
    Open(Instant),
}

/// How long the agent of a finished turn is kept for its suggestion, which takes about a second.
/// Shorter than the delay after which every finished turn is parked.
const SUGGESTION_WAIT: Duration = Duration::from_secs(5);

/// Live prompt-suggestion tracking for one agent session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct PromptSuggestionState {
    /// Whether the running CLI subprocess was launched with prompt suggestions enabled.
    pub launched_enabled: bool,
    /// Whether this chat accepts a late next-message suggestion for the turn that just finished.
    pub window: SuggestionWindow,
}

/// Live data for one agent session: what views may know ([`ChatInfo`], reached like own fields),
/// the transcript, and what only the logic needs.
pub struct AgentSessionState {
    info: ChatInfo,
    /// Changes with every write access to `info`.
    info_revision: Revision,
    pub local_id: LocalSessionId,
    pub messages: MessageLog,
    next_message_id: u64,
    /// The last message to the agent, until it reacted to it.
    pub(crate) delivery: sending::Delivery,
    /// Messages whose delivery is settled since the chat was saved last.
    settled: Vec<u64>,
    /// Session the chat used before a fresh one replaced it, kept so it stays reachable.
    pub previous_remote_session_id: Option<String>,
    /// External tool and session ID when this chat was imported from another tool.
    pub imported_from: Option<ImportedFrom>,
    pub plan_handoff: PlanHandoff,
    /// The last plan rejected with a reason, to notice when the same request comes again.
    pub rejected_plan: Option<RejectedPlan>,
    /// Whether the user stopped the running turn, until it ends.
    pub turn_stopped: bool,
    /// Set once a message was steered into the running turn.
    pub steered_turn: Option<SteeredTurn>,
    pub text_needs_break: bool,
    /// Where the answer in the reply that is written starts.
    pub(crate) answer: answer::AnswerStart,
    /// The last notice that the user stopped a turn.
    pub(crate) stop_notice: Option<u64>,
    /// Owning window ID (`WindowId::as_u64()`) for ephemeral sessions like AI commit generation.
    pub owner_window_id: Option<u64>,
    /// The files the chat changed, collected in the background for the next history handoff.
    pub handoff_files: handoff_files::HandoffFiles,
    /// The run's opening prompt, removable by id if stopped before connection.
    pub automatic_prompt: Option<u64>,
    /// Extra environment for the CLI of an unattended chat (kept for reconnects).
    pub run_env: Vec<(String, String)>,
    /// `run_env` is the environment of a terminal.
    pub(crate) is_terminal_env: bool,
    pub(crate) on_connect: alone::OnConnect,
    pub(crate) next_asks: alone::Asks,
    /// Explicit start config (such as thinking level) for an unattended chat's next connect.
    pub run_config: Option<std::collections::BTreeMap<String, String>>,
    /// Message ID of the notice that says why the running agent-started turn began.
    pub autonomous_notice: Option<u64>,
    /// A picked model the agent only applies fully after a restart.
    pub model_restart: ModelRestart,
    /// Changes of CresoEdit's setup the agent proposed.
    pub(crate) setup: setup::ChatSetup,
    /// Live prompt-suggestion state for the running subprocess and last finished turn.
    pub(crate) prompt_suggestions: PromptSuggestionState,
}

impl Deref for AgentSessionState {
    type Target = ChatInfo;

    fn deref(&self) -> &ChatInfo {
        &self.info
    }
}

impl DerefMut for AgentSessionState {
    fn deref_mut(&mut self) -> &mut ChatInfo {
        self.info_revision = Revision::next();
        &mut self.info
    }
}

impl std::fmt::Debug for AgentSessionState {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AgentSessionState")
            .field("local_id", &self.local_id)
            .field("provider", &self.provider)
            .field("run_state", &self.run_state)
            .finish_non_exhaustive()
    }
}

impl AgentSessionState {
    /// What views may know about the chat.
    pub const fn info(&self) -> &ChatInfo {
        &self.info
    }

    /// A number that changes whenever [`Self::info`] may have changed.
    pub const fn info_revision(&self) -> Revision {
        self.info_revision
    }

    /// Whether a pending operation or an unavailable target prevents sending a prompt.
    pub fn send_blocked(&self) -> bool {
        self.info.send_blocked() || self.target_folder().is_some_and(|folder| folder.is_err())
    }
}

impl AgentSessionState {
    pub fn new(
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
        let info = ChatInfo {
            profile_id: profile.map(|p| p.id.clone()),
            profile_label: profile.map_or_else(|| String::from("Default"), |p| p.label.clone()),
            account_label: profile
                .and_then(|p| p.account_hint.clone())
                .or(cached_account),
            hub_connected: true,
            run_state: AgentRunState::Connecting,
            selected_model: initial_model,
            usage,
            opened_at_ms: unix_millis(),
            ..ChatInfo::new(chat_id, cwd, provider, title)
        };
        Self::with_info(local_id, info, MessageLog::default())
    }

    /// A session with nothing going on.
    fn with_info(local_id: LocalSessionId, info: ChatInfo, messages: MessageLog) -> Self {
        let last_id = messages.iter().map(|message| message.id).max();
        Self {
            info,
            info_revision: Revision::next(),
            local_id,
            messages,
            next_message_id: last_id.unwrap_or(0).saturating_add(1),
            delivery: sending::Delivery::None,
            settled: Vec::new(),
            previous_remote_session_id: None,
            imported_from: None,
            plan_handoff: PlanHandoff::None,
            rejected_plan: None,
            turn_stopped: false,
            steered_turn: None,
            text_needs_break: false,
            answer: answer::AnswerStart::default(),
            stop_notice: None,
            owner_window_id: None,
            handoff_files: handoff_files::HandoffFiles::NotCollected,
            automatic_prompt: None,
            run_env: Vec::new(),
            is_terminal_env: false,
            on_connect: alone::OnConnect::default(),
            next_asks: alone::Asks::default(),
            run_config: None,
            autonomous_notice: None,
            model_restart: ModelRestart::default(),
            setup: setup::ChatSetup::default(),
            prompt_suggestions: PromptSuggestionState::default(),
        }
    }

    pub fn from_stored(local_id: LocalSessionId, stored: StoredChat, hub_connected: bool) -> Self {
        let previous_remote_session_id = stored.previous_remote_session_id;
        let imported_from = stored.imported_from;
        let messages = creso_agents::delegation::settle_interrupted_runs(stored.messages);
        let info = ChatInfo {
            target: stored
                .target
                .map(creso_chats_client::target::TargetInfo::ended),
            profile_id: stored.profile_id,
            profile_label: stored.profile_label,
            account_label: stored.account_label,
            api_key_choice: stored.use_api_key,
            remote_session_id: stored
                .remote_session_id
                .filter(|id| !id.trim().is_empty() && id != "default" && id != "default-thread"),
            hub_connected,
            title_locked: stored.title_locked,
            marked: stored.marked,
            run_state: if hub_connected {
                AgentRunState::Connecting
            } else {
                AgentRunState::Idle
            },
            selected_model: stored.model_id,
            usage: stored.usage,
            prompt_queue: PromptQueue::from_prompts(stored.queue.prompts),
            scheduled_prompts: ScheduledPromptQueue::from_prompts(stored.queue.scheduled),
            needs_history_handoff: stored.needs_history_handoff,
            background: BackgroundWork::restored(stored.cancelled_wakeup_secs),
            approval: stored.approval,
            opened_at_ms: stored.opened_at_ms,
            delegation: creso_agents::delegation::SessionDelegation::enabled(
                stored.delegation.is_on(),
            ),
            ..ChatInfo::new(stored.id, stored.cwd, stored.provider, stored.title)
        };
        Self {
            previous_remote_session_id,
            imported_from,
            setup: setup::ChatSetup::restored(stored.setup_result),
            ..Self::with_info(local_id, info, messages.into())
        }
    }

    /// The saved chat without an agent. Says so in the chat when its last answer was interrupted.
    pub fn from_saved(local_id: LocalSessionId, saved: SavedChat) -> Self {
        let interrupted = saved.chat.turn_running;
        let mut session = Self::from_stored(local_id, saved.chat, false);
        session.queue_paused = saved.queue_paused;
        session.copy_of = saved.copy_of;
        session.being_sent = saved.being_sent;
        // A message that may not have arrived has no answer yet, and asks the user itself.
        let last = session.messages.last().map(|message| message.id);
        if interrupted && last.is_some_and(|last| !session.being_sent.contains(&last)) {
            let notice = ChatText::AnswerInterrupted.text();
            session.push_message(ChatMessageRole::System, notice, Vec::new(), false);
        }
        session
    }

    /// Records the MCP servers a new connection of this chat started with.
    pub fn set_mcp(&mut self, mcp: creso_chats_client::mcp::SessionMcp) {
        self.delegation.guidance_sent =
            mcp.delegation_tools == creso_chats_client::mcp::DelegationTools::Guided;
        if mcp.without_editor && !self.mcp.without_editor {
            let notice = ChatText::StartedWithoutEditor.text();
            self.push_message(ChatMessageRole::System, notice, Vec::new(), false);
        }
        self.mcp = mcp;
        self.mcp_changed = false;
    }

    pub fn apply_profile(&mut self, profile: Option<&AccountProfile>) {
        let profile_id = profile.map(|p| p.id.clone());
        if self.profile_id != profile_id {
            self.account_label = profile.and_then(|p| p.account_hint.clone());
            self.api_key_choice = None;
            self.usage = UsageSnapshot::default();
        }
        self.profile_id = profile_id;
        if let Some(profile) = profile {
            self.profile_label.clone_from(&profile.label);
        }
    }

    /// Deduplicated workspace-relative file paths edited during this chat.
    #[must_use]
    pub fn edited_files(&self) -> Vec<PathBuf> {
        collect_chat_edited_files(
            self.messages.iter().map(Arc::as_ref),
            self.target
                .as_ref()
                .map_or(self.cwd.as_path(), |t| t.path_root()),
        )
    }

    /// Rebinds this chat UI to a freshly spawned hub session under a different account.
    pub fn adopt_switched_account(
        &mut self,
        live_id: LocalSessionId,
        profile: &AccountProfile,
        now: Instant,
    ) {
        self.local_id = live_id;
        self.apply_profile(Some(profile));
        self.reset_for_fresh_session();
        self.hub_connected = true;
        self.run_state = AgentRunState::Connecting;
        self.turn_started_at = Some(now);
    }

    /// Keeps the profile change after a failed reconnect so the next retry uses the new account.
    pub fn mark_account_switch_failed(&mut self, profile: &AccountProfile, err: &str) {
        self.model_restart = ModelRestart::default();
        self.apply_profile(Some(profile));
        self.forget_remote_session();
        self.hub_connected = false;
        self.needs_history_handoff = self.has_handoff_history();
        self.last_error = Some(ChatError::AccountReconnectFailed {
            profile: profile.label.clone(),
            reason: err.to_owned(),
        });
        self.usage_limit_continue = None;
        self.run_state = AgentRunState::Error;
    }

    pub fn finish_plan_review(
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

    pub fn take_plan_continue(&mut self) -> bool {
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
    pub fn find_plan(&self, request_id: &str) -> Option<&AgentPlan> {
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

    pub fn to_stored_chat(&self, archived: bool) -> StoredChat {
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
            use_api_key: self.api_key_choice,
            remote_session_id: self.remote_session_id.clone(),
            previous_remote_session_id: self.previous_remote_session_id.clone(),
            model_id: self.selected_model.clone(),
            title: self.title.clone(),
            title_locked: self.title_locked,
            marked: self.marked,
            target: self.target.as_ref().map(|t| t.binding.clone()),
            cwd: self.cwd.clone(),
            messages,
            usage: self.usage.clone(),
            archived,
            needs_history_handoff: self.needs_history_handoff,
            cancelled_wakeup_secs: self.background.cancelled_note_secs(),
            setup_result: self.setup.saved(),
            queue: StoredPromptQueue {
                // A steer the agent has not answered yet is saved as queued, so it is never lost.
                // Whether it arrived is unknown then: the user decides whether it goes out again.
                prompts: self
                    .pending_steers
                    .iter()
                    .chain(self.prompt_queue.iter())
                    .cloned()
                    .collect(),
                scheduled: self.scheduled_prompts.iter().cloned().collect(),
                // A busy chat drains its queue after the turn; an idle one with prompts is paused.
                resume: !self.prompt_queue.is_empty()
                    && self.pending_steers.is_empty()
                    && self.run_state.is_busy(),
            },
            turn_running: !archived
                && matches!(
                    self.run_state,
                    AgentRunState::Working | AgentRunState::WaitingForApproval
                ),
            updated_at_secs: 0,
            opened_at_ms: self.opened_at_ms,
            delegation: self.delegation.enabled.into(),
            approval: self.approval,
            imported_from: self.imported_from.clone(),
        }
    }

    pub(super) fn sync_selected_model_from_options(&mut self) {
        if let Some(opt) = self.config_options.iter().find(|opt| opt.is_model_option())
            && !opt.current_value.trim().is_empty()
        {
            self.selected_model = Some(opt.current_value.clone());
        }
    }

    /// Idle connected sessions can drop their CLI subprocess without losing chat history.
    ///
    /// Busy turns and active rewinds keep the process so parallel agents and approvals stay alive.
    /// So do running background tasks and a pending wake-up: the CLI runs and times them.
    pub fn can_park_subprocess(&self, now: SystemTime) -> bool {
        self.hub_connected
            && self.delegation.child.is_none()
            && self.delegation.active == 0
            && self.delegation.wake.is_none()
            && !self.run_state.is_busy()
            && !self.rewinding
            && !self.background.keeps_alive(now)
    }

    /// True when a finished turn can be automatically parked with zero data loss on resume.
    pub fn can_auto_park_after_turn(&self, now: SystemTime) -> bool {
        self.can_park_subprocess(now)
            && !self.ephemeral
            && self.pending_permission.is_none()
            && self.pending_plan.is_none()
            && self.prompt_queue.is_empty()
            && self.remote_session_id.is_some()
    }

    /// An archived chat shown for reading: it offers no actions that change the chat.
    pub const fn is_read_only(&self) -> bool {
        self.local_id == ARCHIVE_PREVIEW_ID
    }

    /// True when a user message in this Codex session has a valid checkpoint for rewinding.
    pub fn can_rewind(&self, message: &ChatMessage) -> bool {
        !self.is_read_only() && self.info.can_rewind(message)
    }

    /// Takes over a next-message suggestion when this chat is idle after a finished turn with
    /// nothing open or queued. An empty update clears any current suggestion.
    pub fn apply_prompt_suggestion(&mut self, suggestion: Option<String>) {
        let Some(text) = suggestion.filter(|text| !text.trim().is_empty()) else {
            self.prompt_suggestion = None;
            return;
        };
        if self.prompt_suggestions.window == SuggestionWindow::Closed
            || !self.provider.supports_prompt_suggestions()
            || self.ephemeral
            || self.full_auto
            || self.run_state != AgentRunState::Idle
            || self.pending_permission.is_some()
            || self.pending_plan.is_some()
            || !self.prompt_queue.is_empty()
            || !self.pending_steers.is_empty()
        {
            return;
        }
        self.prompt_suggestion = Some(text);
    }

    /// Clears any shown suggestion and rejects late ones from earlier turns until a new turn ends.
    pub fn clear_prompt_suggestion(&mut self) {
        if self.prompt_suggestion.is_some() {
            self.prompt_suggestion = None;
        }
        self.prompt_suggestions.window = SuggestionWindow::Closed;
    }

    /// Whether the agent just finished a turn and its suggestion may still arrive, so that its
    /// process has to stay for a moment.
    pub fn is_awaiting_prompt_suggestion(&self, now: Instant) -> bool {
        self.prompt_suggestions.launched_enabled
            && self.info.prompt_suggestion.is_none()
            && matches!(self.prompt_suggestions.window, SuggestionWindow::Open(since)
                if now.saturating_duration_since(since) < SUGGESTION_WAIT)
    }

    /// Whether this connected suggestion-capable chat was launched with a different
    /// prompt-suggestions setting than `setting_enabled` and can safely restart before its next
    /// prompt.
    pub fn is_prompt_suggestions_restart_due(
        &self,
        setting_enabled: bool,
        now: SystemTime,
    ) -> bool {
        self.provider.supports_prompt_suggestions()
            && !self.full_auto
            && self.prompt_suggestions.launched_enabled != setting_enabled
            && self.can_restart_before_prompt(now)
    }

    /// Marks the UI session as dormant after its hub subprocess has been closed.
    pub fn mark_parked(&mut self) {
        self.end_of_agent();
        self.hub_connected = false;
        self.prompt_suggestions = PromptSuggestionState::default();
        self.setup.turn_ended();
        self.settle_model_restart();
        self.turn_started_at = None;
        self.end_background_work();
        self.requeue_pending_steers();
        if self.run_state != AgentRunState::Error {
            self.run_state = AgentRunState::Idle;
        }
    }

    pub fn push_message(
        &mut self,
        role: ChatMessageRole,
        text: String,
        attachments: Vec<ContextAttachment>,
        streaming: bool,
    ) -> &mut ChatMessage {
        let id = self.next_message_id;
        self.next_message_id = self.next_message_id.saturating_add(1);
        let provider = (role == ChatMessageRole::Assistant).then_some(self.provider);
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
            created_at_secs: Some(unix_millis() / 1000).filter(|secs| *secs > 0),
            provider,
            answer_start: None,
        })))
    }

    /// Whether the last message is a reply that is still being written.
    pub(crate) fn is_writing(&self) -> bool {
        self.messages
            .last()
            .is_some_and(|last| last.role == ChatMessageRole::Assistant && last.is_streaming)
    }

    /// What the running turn does, as its message shows.
    pub fn step(&self) -> Step {
        Step::of(
            self.messages.last().map(AsRef::as_ref),
            self.text_needs_break,
        )
    }

    pub(crate) fn ensure_streaming_assistant(&mut self) -> Option<&mut ChatMessage> {
        if !self.is_writing() {
            self.text_needs_break = false;
            self.answer = answer::AnswerStart::default();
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

    pub fn message_text(&self, id: u64) -> Option<&str> {
        self.messages
            .iter()
            .find(|message| message.id == id)
            .map(|message| message.text.as_str())
    }
}

#[cfg(test)]
mod tests;
