//! What a chat offers and shows, and the simple changes both sides make alike.

use std::collections::{BTreeMap, BTreeSet, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use creso_agents::delegation::SessionDelegation;
use creso_agents::{
    AccountProfile, AgentRunState, BackgroundWork, ChatMessage, ChatMessageRole, PromptQueue,
    ProviderId, QueuedPrompt, ScheduledPromptQueue, UsageSnapshot,
};

use super::ChatInfo;
use crate::mcp::SessionMcp;

impl ChatInfo {
    /// A chat that does nothing and has no agent yet.
    #[must_use]
    pub fn new(chat_id: String, cwd: PathBuf, provider: ProviderId, title: String) -> Self {
        Self {
            chat_id,
            target: None,
            cwd,
            provider,
            profile_id: None,
            profile_label: String::new(),
            account_label: None,
            api_key_choice: None,
            remote_session_id: None,
            hub_connected: false,
            title,
            title_locked: false,
            marked: false,
            run_state: AgentRunState::Idle,
            selected_model: None,
            models: Arc::default(),
            config_options: Arc::default(),
            commands: None,
            prompt_suggestion: None,
            usage: UsageSnapshot::default(),
            pending_permission: None,
            queued_permissions: VecDeque::new(),
            pending_plan: None,
            attachments: Vec::new(),
            pending_image_pastes: HashSet::new(),
            supports_images: None,
            supports_steering: false,
            prompt_queue: PromptQueue::default(),
            pending_steers: Vec::new(),
            scheduled_prompts: ScheduledPromptQueue::default(),
            queue_paused: false,
            being_sent: Vec::new(),
            copy_of: None,
            usage_limit_continue: None,
            send_now: None,
            turn_started_at: None,
            last_turn_duration: None,
            last_error: None,
            ephemeral: false,
            rewinding: false,
            needs_history_handoff: false,
            full_auto: false,
            approval: None,
            unasked: None,
            unasked_prompts: BTreeSet::new(),
            background: BackgroundWork::default(),
            opened_at_ms: 0,
            mcp: SessionMcp::default(),
            mcp_changed: false,
            delegation: SessionDelegation::default(),
        }
    }

    /// Whether a pending operation or an unavailable target prevents sending a prompt.
    #[must_use]
    pub fn send_blocked(&self) -> bool {
        self.rewinding
            || !self.pending_image_pastes.is_empty()
            || self.target.as_ref().is_some_and(|t| t.location().is_err())
    }

    /// The next message the agent suggests, while the chat only waits for the user to write one.
    #[must_use]
    pub fn suggested_message(&self) -> Option<&str> {
        if self.run_state != AgentRunState::Idle
            || self.pending_permission.is_some()
            || self.pending_plan.is_some()
            || !self.prompt_queue.is_empty()
            || !self.pending_steers.is_empty()
            || !self.attachments.is_empty()
            || self.send_blocked()
        {
            return None;
        }
        let text = self.prompt_suggestion.as_deref()?.trim();
        (!text.is_empty()).then_some(text)
    }

    /// Whether anything besides messages waits in the chat.
    #[must_use]
    pub fn has_waiting_content(&self) -> bool {
        !self.attachments.is_empty()
            || !self.prompt_queue.is_empty()
            || !self.scheduled_prompts.is_empty()
            || self.pending_permission.is_some()
            || self.pending_plan.is_some()
            || !self.pending_image_pastes.is_empty()
    }

    /// Thought/effort values currently active on this chat (keeps reconnect from resetting them).
    pub fn thought_config_overrides(&self) -> BTreeMap<String, String> {
        self.config_options
            .iter()
            .filter(|opt| opt.is_thought_option())
            .filter(|opt| !opt.current_value.trim().is_empty())
            .map(|opt| (opt.id.clone(), opt.current_value.clone()))
            .collect()
    }

    /// Idle, but the agent still runs background tasks or waits for a wake-up.
    pub fn has_background_work(&self, now: SystemTime) -> bool {
        self.run_state == AgentRunState::Idle && self.background.keeps_alive(now)
    }

    /// How long the running turn takes, or how long the last one took.
    pub fn turn_duration(&self, now: Instant) -> Option<Duration> {
        self.turn_started_at
            .filter(|_| self.run_state.is_busy())
            .map(|started| now.saturating_duration_since(started))
            .or(self.last_turn_duration)
    }

    /// Returns the currently selected model label for display in headers.
    pub fn active_model_label(&self) -> Option<&str> {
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

    /// True when a user message in this Codex session has a valid checkpoint for rewinding.
    pub fn can_rewind(&self, message: &ChatMessage) -> bool {
        self.target.is_none()
            && self.delegation.active == 0
            && self.delegation.wake.is_none()
            && self.provider == ProviderId::Codex
            && message.role == ChatMessageRole::User
            && self.remote_session_id.as_deref().is_some_and(|thread| {
                message
                    .checkpoint
                    .as_ref()
                    .is_some_and(|checkpoint| checkpoint.belongs_to(thread))
            })
    }

    /// `profile` (this chat's account profile) as this chat runs it.
    #[must_use]
    pub fn chat_profile(&self, profile: &AccountProfile) -> AccountProfile {
        profile.with_api_key_choice(self.api_key_choice)
    }

    /// Whether this chat runs on the stored API key, with `profile` as its account profile.
    #[must_use]
    pub fn uses_api_key(&self, profile: &AccountProfile) -> bool {
        profile.supports_api_key() && self.api_key_choice.unwrap_or(profile.use_api_key)
    }

    /// Whether this chat runs differently from `profile`'s default, so what it learns about its
    /// account must not be written to the profile.
    #[must_use]
    pub fn overrides_api_key(&self, profile: &AccountProfile) -> bool {
        self.uses_api_key(profile) != profile.uses_api_key()
    }

    /// Runs this chat on the stored API key (`true`) or on `profile`'s sign-in. Shows the
    /// account the chat now uses and drops the plan and quota windows of the other one. The
    /// caller reconnects the CLI. Returns whether anything changed.
    pub fn choose_api_key(&mut self, profile: &AccountProfile, use_api_key: bool) -> bool {
        if !profile.supports_api_key() || self.uses_api_key(profile) == use_api_key {
            return false;
        }
        self.api_key_choice = Some(use_api_key);
        self.account_label = self.chat_profile(profile).account_hint;
        self.usage.quota_windows.clear();
        self.usage.plan_label = None;
        true
    }

    /// Only switch between turns, once outstanding requests to the old provider are resolved.
    pub const fn can_switch_provider(&self) -> bool {
        !self.ephemeral && self.can_switch_account()
    }

    /// Only change the account between turns, with nothing pending and no rewind running.
    pub const fn can_switch_account(&self) -> bool {
        !self.rewinding
            && !self.run_state.is_busy()
            && self.pending_permission.is_none()
            && self.pending_plan.is_none()
    }

    /// Whether queued messages can be steered into the running turn (the Steer button shows).
    pub const fn offers_steering(&self) -> bool {
        self.supports_steering
            && self.hub_connected
            && matches!(
                self.run_state,
                AgentRunState::Working | AgentRunState::WaitingForApproval
            )
    }

    /// Whether a steer can go out now: not while a permission answer or "Send now" is pending.
    pub fn can_steer(&self) -> bool {
        self.offers_steering()
            && self.run_state == AgentRunState::Working
            && self.send_now.is_none()
            && !self.rewinding
            && !self.needs_history_handoff
    }

    /// Takes a queued prompt out of the queue to steer it into the running turn.
    pub fn take_for_steer(&mut self, id: u64) -> Option<QueuedPrompt> {
        if !self.can_steer() {
            return None;
        }
        let prompt = self.prompt_queue.remove(id)?;
        self.pending_steers.push(prompt.clone());
        Some(prompt)
    }

    /// Prompt set to dispatch when the background CLI connection is ready.
    pub fn connecting_prompt(&self) -> Option<&QueuedPrompt> {
        if self.run_state != AgentRunState::Connecting || !self.hub_connected {
            return None;
        }
        self.next_queued_prompt()
    }

    pub fn next_queued_prompt(&self) -> Option<&QueuedPrompt> {
        self.prompt_queue
            .iter()
            .find(|item| self.send_now.is_none_or(|id| id == item.id))
    }

    /// Removes queued prompt `id` and clears a pending "Send now" that pointed to it, so the
    /// queue does not wait for a message that is gone. Returns whether the prompt was queued.
    pub fn remove_queued_prompt(&mut self, id: u64) -> bool {
        if self.send_now == Some(id) {
            self.send_now = None;
        }
        self.prompt_queue.remove(id).is_some()
    }
}
