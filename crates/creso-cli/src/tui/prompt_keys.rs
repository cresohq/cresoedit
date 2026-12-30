//! Key handling for permission, plan, picker, and usage-limit overlays in the TUI.

use std::time::Instant;

use creso_agents::{AgentPlan, PermissionRequest, ProviderId};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::app::{AppAction, TuiApp};
use super::picker::PickerKind;
use crate::chat_settings::ChatMode;
use crate::client::Switch;
use crate::permissions::{PermissionReply, parse_permission_choice, reply_option_id};
use crate::prompts::PendingPrompt;

impl TuiApp {
    pub(super) fn handle_limit_key(&mut self, key: KeyEvent) -> Option<AppAction> {
        match key.code {
            KeyCode::Char('p' | 'P') => {
                self.usage_limit_notice = None;
                return Some(AppAction::OpenPicker(PickerKind::Provider));
            }
            KeyCode::Char('c' | 'C') if self.goes_on_after_limit() => {
                self.usage_limit_notice = None;
                self.client.cancel_limit_wait();
            }
            KeyCode::Char('r' | 'R') | KeyCode::Esc | KeyCode::Enter => {
                self.usage_limit_notice = None;
            }
            _ => {}
        }
        None
    }

    /// Whether the chat goes on by itself once the usage limit is over.
    pub(crate) fn goes_on_after_limit(&self) -> bool {
        let chat = self.client.chat();
        chat.is_some_and(|chat| chat.usage_limit_continue.is_some())
    }

    pub(super) fn handle_picker_key(&mut self, key: KeyEvent) {
        let Some(picker) = &mut self.picker else {
            return;
        };
        match key.code {
            KeyCode::Esc => self.picker = None,
            KeyCode::Up => picker.move_up(),
            KeyCode::Down => picker.move_down(),
            KeyCode::Backspace => picker.edit_search(|search| {
                search.pop();
            }),
            KeyCode::Char(ch) if !key.modifiers.contains(KeyModifiers::ALT) => {
                picker.edit_search(|search| search.push(ch));
            }
            KeyCode::Enter => {
                let kind = picker.kind;
                let Some(choice) = picker.current().cloned() else {
                    return;
                };
                self.picker = None;
                match kind {
                    PickerKind::Provider => {
                        if let Some(provider) = ProviderId::parse(&choice.value) {
                            self.client.switch(Switch::Provider(provider));
                        }
                    }
                    PickerKind::Profile => self.client.switch(Switch::Account(choice.value)),
                    PickerKind::Model => self.choose_model(&choice.value),
                    PickerKind::Mode => {
                        if let Some(mode) = ChatMode::parse(&choice.value) {
                            self.choose_mode(mode);
                        }
                    }
                    PickerKind::Effort => self.choose_effort(&choice.value),
                    PickerKind::Chats | PickerKind::Archived => {
                        self.client.open_chat(choice.value);
                    }
                }
            }
            _ => {}
        }
    }

    pub(super) fn handle_prompt_key(&mut self, key: KeyEvent) {
        if key.modifiers.contains(KeyModifiers::CONTROL)
            || key.modifiers.contains(KeyModifiers::ALT)
        {
            return;
        }
        let Some(front) = self.client.prompts.front().cloned() else {
            return;
        };
        // Any other key means the user is typing text: `y` in "why" must not approve.
        let navigates = matches!(
            key.code,
            KeyCode::Up | KeyCode::Down | KeyCode::PageUp | KeyCode::PageDown
        );
        if !navigates && (self.prompt_guard_active() || !answers_prompt(key.code, &front)) {
            self.prompt_shown_at = Some(Instant::now());
            return;
        }
        match front {
            PendingPrompt::Permission(req) => self.handle_permission_key(key, &req),
            PendingPrompt::Plan(plan) => self.handle_plan_key(key, &plan),
        }
    }

    fn handle_permission_key(&mut self, key: KeyEvent, req: &PermissionRequest) {
        let total = req.options.len() + 1;
        let reply = match key.code {
            KeyCode::Up => {
                self.prompt_cursor = self.prompt_cursor.saturating_sub(1);
                return;
            }
            KeyCode::Down => {
                if self.prompt_cursor + 1 < total {
                    self.prompt_cursor += 1;
                }
                return;
            }
            KeyCode::Esc | KeyCode::Char('n' | 'N') => Some(PermissionReply::Deny),
            KeyCode::Char('y' | 'Y') => parse_permission_choice("y", &req.options),
            KeyCode::Char(ch) if ch.is_ascii_digit() => {
                parse_permission_choice(&ch.to_string(), &req.options)
            }
            KeyCode::Enter => {
                let option = req.options.get(self.prompt_cursor);
                Some(option.map_or(PermissionReply::Deny, |option| {
                    PermissionReply::OptionId(option.option_id.clone())
                }))
            }
            _ => None,
        };
        if let Some(reply) = reply {
            let option_id = reply_option_id(reply, &req.options);
            self.client.answer_permission(req, option_id);
        }
    }

    fn handle_plan_key(&mut self, key: KeyEvent, plan: &AgentPlan) {
        let accepted = match key.code {
            KeyCode::Char('y' | 'Y') => true,
            KeyCode::Esc | KeyCode::Char('n' | 'N') | KeyCode::Enter => false,
            _ => return,
        };
        self.client.answer_plan(&plan.request_id, accepted);
    }
}

/// Whether `code` answers `prompt`, as opposed to being part of typed text.
fn answers_prompt(code: KeyCode, prompt: &PendingPrompt) -> bool {
    match (code, prompt) {
        (KeyCode::Esc | KeyCode::Enter | KeyCode::Char('y' | 'Y' | 'n' | 'N'), _) => true,
        (KeyCode::Char(ch), PendingPrompt::Permission(req)) if ch.is_ascii_digit() => {
            parse_permission_choice(&ch.to_string(), &req.options).is_some()
        }
        _ => false,
    }
}
