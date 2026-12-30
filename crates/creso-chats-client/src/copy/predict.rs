//! What the user just did, shown before the logic confirms it.

use std::sync::Arc;
use std::time::SystemTime;

use creso_agents::{
    AgentRunState, ChatMessage, ChatMessageRole, ContextAttachment, clamp_chat_title,
};

use super::ChatCopy;
use super::requests::Requests;
use crate::clock::Clock;
use crate::protocol::{ChatAction, SendMode};

/// The visible part of a request.
#[derive(Debug)]
pub(super) struct Prediction {
    action: ChatAction,
    at: Clock,
}

impl Prediction {
    pub(super) fn of(action: &ChatAction, at: Clock) -> Self {
        Self {
            action: action.clone(),
            at,
        }
    }

    /// Whether `action` shows something at once.
    pub(super) const fn shows(action: &ChatAction) -> bool {
        matches!(
            action,
            ChatAction::Send { .. }
                | ChatAction::EditQueued { .. }
                | ChatAction::RemoveQueued { .. }
                | ChatAction::ClearQueue { .. }
                | ChatAction::ResumeQueue
                | ChatAction::SettleSent { .. }
                | ChatAction::CancelPlanned { .. }
                | ChatAction::AnswerPermission { .. }
                | ChatAction::AnswerPlan { .. }
                | ChatAction::SetOption { .. }
                | ChatAction::OwnApproval { .. }
                | ChatAction::SwitchProvider { .. }
                | ChatAction::Rename { .. }
                | ChatAction::Mark { .. }
                | ChatAction::Delegate { .. }
                | ChatAction::SetAttachments { .. }
                | ChatAction::CancelLimitWait
        )
    }
}

impl ChatCopy {
    /// Goes back to the confirmed state. Returns whether anything was on top of it.
    pub(super) fn withdraw(&mut self) -> bool {
        let Some(confirmed) = self.confirmed.take() else {
            return false;
        };
        **self = *confirmed;
        let kept = self.messages.len().saturating_sub(self.unconfirmed);
        if self.is_read {
            self.messages.truncate(kept);
        }
        self.unconfirmed = 0;
        true
    }

    /// Shows what the open requests do, on top of the confirmed state.
    pub(super) fn predict(&mut self, requests: &Requests) {
        let mut predictions = requests.predictions(self.chat_key).peekable();
        if predictions.peek().is_none() {
            return;
        }
        self.confirmed = Some(Box::new((**self).clone()));
        for prediction in predictions {
            self.show(prediction);
        }
    }

    fn show(&mut self, prediction: &Prediction) {
        match &prediction.action {
            ChatAction::Send {
                text,
                attachments,
                mode,
                unasked,
            } => self.show_sent(text, attachments, (*mode, *unasked), prediction.at),
            ChatAction::EditQueued {
                id,
                text,
                attachments,
            } => {
                self.prompt_queue.edit(*id, text, attachments.clone());
            }
            ChatAction::RemoveQueued { id } => {
                self.remove_queued_prompt(*id);
            }
            ChatAction::ClearQueue { keep: Some(id) } => self.prompt_queue.clear_except(*id),
            ChatAction::ClearQueue { keep: None } => self.prompt_queue.clear(),
            ChatAction::ResumeQueue => self.queue_paused = false,
            ChatAction::SettleSent { message, .. } => self.being_sent.retain(|id| id != message),
            ChatAction::CancelPlanned { id: Some(id) } => {
                self.scheduled_prompts.remove(*id);
            }
            ChatAction::CancelPlanned { id: None } => self.scheduled_prompts.clear(),
            ChatAction::AnswerPermission { request_id, .. } => {
                if self.settle_permission(request_id) && self.pending_permission.is_none() {
                    self.run_state = AgentRunState::Working;
                }
            }
            ChatAction::AnswerPlan { request_id, .. } => {
                if self.open_plan() == Some(request_id) {
                    self.pending_plan = None;
                }
            }
            ChatAction::SetOption {
                option_id, value, ..
            } => {
                let options = Arc::make_mut(&mut self.config_options);
                if let Some(option) = options.iter_mut().find(|option| option.id == *option_id) {
                    option.current_value.clone_from(value);
                }
            }
            ChatAction::OwnApproval { mode } => self.approval = Some(*mode),
            ChatAction::SwitchProvider { provider } => {
                self.provider = *provider;
                self.prompt_suggestion = None;
            }
            ChatAction::Rename { title } => {
                self.title = clamp_chat_title(title);
                self.title_locked = true;
            }
            ChatAction::Mark { marked } => self.marked = *marked,
            ChatAction::Delegate { enabled } => self.delegation.enabled = *enabled,
            ChatAction::SetAttachments { attachments } => {
                self.attachments.clone_from(attachments);
            }
            ChatAction::CancelLimitWait => self.usage_limit_continue = None,
            _ => {}
        }
    }

    /// A message the user sent: in the transcript, or where it waits.
    fn show_sent(
        &mut self,
        text: &str,
        items: &[ContextAttachment],
        (mode, unasked): (SendMode, bool),
        at: Clock,
    ) {
        let text = text.trim().to_owned();
        if text.is_empty() && items.is_empty() {
            return;
        }
        if let SendMode::At(time) = mode {
            self.scheduled_prompts.enqueue(text, items.to_vec(), time);
            return;
        }
        if self.run_state.is_busy() || self.rewinding || !self.prompt_queue.is_empty() {
            self.prompt_suggestion = None;
            let id = self.prompt_queue.enqueue(text, items.to_vec());
            if unasked {
                self.unasked_prompts.insert(id);
            }
            return;
        }
        self.prompt_suggestion = None;
        if self.is_read {
            let last = self.messages.last().map_or(0, |message| message.id);
            self.messages.push(Arc::new(ChatMessage {
                id: last.saturating_add(1),
                role: ChatMessageRole::User,
                text,
                thinking: String::new(),
                tool_calls: Vec::new(),
                context_chips: items.to_vec(),
                checkpoint: None,
                plan: None,
                is_streaming: false,
                created_at_secs: at
                    .time
                    .duration_since(SystemTime::UNIX_EPOCH)
                    .ok()
                    .map(|since| since.as_secs()),
                provider: None,
                answer_start: None,
            }));
        }
        self.unconfirmed = self.unconfirmed.saturating_add(1);
        self.last_error = None;
        self.unasked = unasked.then(Default::default);
        self.turn_started_at = Some(at.now);
        self.run_state = if self.hub_connected {
            AgentRunState::Working
        } else {
            AgentRunState::Connecting
        };
    }
}
