//! GPUI-independent agent session state and transitions.

use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use creso_agents::{
    AccountProfile, AgentPlan, AgentRunState, ChatMessage, ChatMessageRole, ConfigOption,
    ContextAttachment, LocalSessionId, ModelInfo, PermissionRequest, PlanDecision, PromptQueue,
    ProviderId, QueuedPrompt, StoredChat, ToolCallStatus, UsageSnapshot, collect_chat_edited_files,
};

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
    pub(crate) cwd: PathBuf,
    pub(crate) provider: ProviderId,
    pub(crate) profile_id: Option<String>,
    pub(crate) profile_label: String,
    pub(crate) account_label: Option<String>,
    pub(crate) remote_session_id: Option<String>,
    pub(crate) hub_connected: bool,
    pub(crate) title: String,
    /// User renamed this chat; ignore subsequent provider title updates.
    pub(crate) title_locked: bool,
    pub(crate) run_state: AgentRunState,
    pub(crate) selected_model: Option<String>,
    pub(crate) models: Vec<ModelInfo>,
    pub(crate) config_options: Vec<ConfigOption>,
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
    pub(crate) prompt_queue: PromptQueue,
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
}

impl AgentSessionState {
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
        Self {
            local_id,
            chat_id,
            cwd,
            provider,
            profile_id: profile.map(|p| p.id.clone()),
            profile_label: profile.map_or_else(|| String::from("Default"), |p| p.label.clone()),
            account_label: profile.and_then(|p| p.account_hint.clone()),
            remote_session_id: None,
            hub_connected: true,
            title,
            title_locked: false,
            run_state: AgentRunState::Connecting,
            selected_model: initial_model,
            models: Vec::new(),
            config_options: Vec::new(),
            usage: UsageSnapshot::default(),
            messages: Vec::new(),
            next_message_id: 1,
            pending_permission: None,
            pending_plan: None,
            plan_handoff: PlanHandoff::None,
            attachments: Vec::new(),
            pending_image_pastes: HashSet::new(),
            supports_images: None,
            prompt_queue: PromptQueue::default(),
            send_now: None,
            text_needs_break: false,
            turn_started_at: Some(Instant::now()),
            last_turn_duration: None,
            last_error: None,
            ephemeral: false,
            owner_window_id: None,
            rewinding: false,
            needs_history_handoff: false,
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
            cwd: stored.cwd,
            provider: stored.provider,
            profile_id: stored.profile_id,
            profile_label: stored.profile_label,
            account_label: stored.account_label,
            remote_session_id,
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
            usage: stored.usage,
            messages: stored.messages,
            next_message_id: next_id,
            pending_permission: None,
            pending_plan: None,
            plan_handoff: PlanHandoff::None,
            attachments: Vec::new(),
            pending_image_pastes: HashSet::new(),
            supports_images: None,
            prompt_queue: PromptQueue::default(),
            send_now: None,
            text_needs_break: false,
            turn_started_at: hub_connected.then(Instant::now),
            last_turn_duration: None,
            last_error: None,
            ephemeral: false,
            owner_window_id: None,
            rewinding: false,
            needs_history_handoff: stored.needs_history_handoff,
        }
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
        collect_chat_edited_files(self.messages.iter().map(Arc::as_ref), &self.cwd)
    }

    /// Rebinds this chat UI to a freshly spawned hub session under a different account.
    pub(crate) fn adopt_switched_account(
        &mut self,
        live_id: LocalSessionId,
        profile: &AccountProfile,
    ) {
        self.local_id = live_id;
        self.apply_profile(Some(profile));
        self.remote_session_id = None;
        self.hub_connected = true;
        self.supports_images = None;
        self.models.clear();
        self.config_options.clear();
        self.pending_permission = None;
        self.pending_plan = None;
        self.plan_handoff = PlanHandoff::None;
        self.run_state = AgentRunState::Connecting;
        self.turn_started_at = Some(Instant::now());
        self.last_error = None;
        self.needs_history_handoff = self.messages.iter().any(|message| {
            matches!(
                message.role,
                ChatMessageRole::User | ChatMessageRole::Assistant
            ) && !message.text.trim().is_empty()
        });
        if let Some(last) = self.messages.last_mut().filter(|last| last.is_streaming) {
            Arc::make_mut(last).is_streaming = false;
        }
    }

    /// Keeps the profile change after a failed reconnect so the next retry uses the new account.
    pub(crate) fn mark_account_switch_failed(&mut self, profile: &AccountProfile, err: &str) {
        self.apply_profile(Some(profile));
        self.remote_session_id = None;
        self.hub_connected = false;
        self.needs_history_handoff = self.messages.iter().any(|message| {
            matches!(
                message.role,
                ChatMessageRole::User | ChatMessageRole::Assistant
            ) && !message.text.trim().is_empty()
        });
        self.last_error = Some(format!(
            "Failed to reconnect under “{}”: {err}",
            profile.label
        ));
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
            model_id: self.selected_model.clone(),
            title: self.title.clone(),
            title_locked: self.title_locked,
            cwd: self.cwd.clone(),
            messages,
            usage: self.usage.clone(),
            archived,
            needs_history_handoff: self.needs_history_handoff,
            updated_at_secs: 0,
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
    pub(crate) const fn can_park_subprocess(&self) -> bool {
        self.hub_connected && !self.run_state.is_busy() && !self.rewinding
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

    /// True when a user message in this Codex session has a valid checkpoint for rewinding.
    pub(crate) fn can_rewind(&self, message: &ChatMessage) -> bool {
        self.provider == ProviderId::Codex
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

    pub(super) fn activity_label(&self) -> &str {
        match self.run_state {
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
mod tests {
    use super::*;

    #[test]
    fn chat_snapshots_share_completed_messages_and_isolate_later_edits() -> Result<(), &'static str>
    {
        let mut session = AgentSessionState::new(
            1,
            "chat".into(),
            PathBuf::from("workspace"),
            ProviderId::Codex,
            None,
            None,
            "Example".into(),
        );
        session.push_message(
            ChatMessageRole::Assistant,
            "Completed".into(),
            Vec::new(),
            false,
        );
        let saved = session.to_stored_chat(false);
        let original = saved.messages.first().ok_or("missing saved message")?;
        assert!(Arc::ptr_eq(
            session.messages.first().ok_or("missing live message")?,
            original,
        ));

        session
            .last_message_mut()
            .ok_or("missing live message")?
            .text
            .push('!');
        assert_eq!(original.text, "Completed");
        assert_eq!(session.message_text(original.id), Some("Completed!"));
        Ok(())
    }

    #[test]
    fn stored_chat_restores_message_ids_and_drops_placeholder_remote_id() {
        let mut session = AgentSessionState::new(
            1,
            "chat".into(),
            PathBuf::from("workspace"),
            ProviderId::Codex,
            None,
            Some("model".into()),
            "Example".into(),
        );
        session.remote_session_id = Some("default-thread".into());
        session.push_message(
            ChatMessageRole::Assistant,
            "partial".into(),
            Vec::new(),
            true,
        );
        let mut stored = session.to_stored_chat(false);
        assert_eq!(
            stored.messages.first().map(|message| message.is_streaming),
            Some(false)
        );
        if let Some(message) = stored.messages.first_mut() {
            Arc::make_mut(message).id = 12;
        }

        let mut restored = AgentSessionState::from_stored(2, stored, false);
        assert_eq!(restored.local_id, 2);
        assert_eq!(restored.remote_session_id, None);
        assert_eq!(restored.selected_model.as_deref(), Some("model"));
        assert_eq!(restored.run_state, AgentRunState::Idle);
        assert!(!restored.hub_connected);
        let reply = restored.ensure_streaming_assistant();
        assert_eq!(reply.map(|message| message.id), Some(13));
    }

    #[test]
    fn formats_elapsed_time_with_seconds_or_minutes() {
        assert_eq!(format_elapsed(Duration::from_secs(59)), "59s");
        assert_eq!(format_elapsed(Duration::from_secs(60)), "1:00");
        assert_eq!(format_elapsed(Duration::from_secs(126)), "2:06");
    }

    #[test]
    fn parks_only_idle_connected_sessions_and_preserves_history() {
        let mut session = AgentSessionState::new(
            7,
            "chat".into(),
            PathBuf::from("workspace"),
            ProviderId::Cursor,
            None,
            None,
            "Warm".into(),
        );
        session.hub_connected = true;
        session.run_state = AgentRunState::Idle;
        session.push_message(ChatMessageRole::User, "keep me".into(), Vec::new(), false);
        assert!(session.can_park_subprocess());

        session.run_state = AgentRunState::Working;
        assert!(!session.can_park_subprocess());

        session.run_state = AgentRunState::Idle;
        session.mark_parked();
        assert!(!session.hub_connected);
        assert_eq!(session.run_state, AgentRunState::Idle);
        assert_eq!(session.message_text(1), Some("keep me"));
        assert!(!session.can_park_subprocess());
    }

    #[test]
    fn account_switch_marks_history_handoff_and_round_trips_through_store() {
        let mut session = AgentSessionState::new(
            3,
            "chat".into(),
            PathBuf::from("workspace"),
            ProviderId::Codex,
            None,
            None,
            "Example".into(),
        );
        session.push_message(
            ChatMessageRole::User,
            "Fix the parser".into(),
            Vec::new(),
            false,
        );
        session.remote_session_id = Some("old-thread".into());
        let profile = AccountProfile {
            id: String::from("codex-work"),
            provider: ProviderId::Codex,
            label: String::from("Work"),
            account_hint: None,
            config_dir: None,
            is_default: false,
        };
        session.adopt_switched_account(9, &profile);
        assert_eq!(session.local_id, 9);
        assert!(session.needs_history_handoff);
        assert_eq!(session.remote_session_id, None);
        assert_eq!(session.profile_id.as_deref(), Some("codex-work"));

        let stored = session.to_stored_chat(false);
        assert!(stored.needs_history_handoff);
        let restored = AgentSessionState::from_stored(11, stored, false);
        assert!(restored.needs_history_handoff);
    }
}
