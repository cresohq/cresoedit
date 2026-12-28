//! Key handling for permission, plan, picker, and usage-limit overlays in the TUI.

use std::time::Instant;

use creso_agents::{AgentPlan, PLAN_CONTINUE_PROMPT, PermissionRequest, ProviderId};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::app::{AppAction, TuiApp};
use super::picker::PickerKind;
use crate::chat_settings::ChatMode;
use crate::permissions::{deny_option_id, parse_permission_choice, reply_option_id};
use crate::prompts::PendingPrompt;

impl TuiApp {
    pub(super) fn handle_limit_key(&mut self, key: KeyEvent) -> Vec<AppAction> {
        match key.code {
            KeyCode::Char('p' | 'P') => {
                self.usage_limit_notice = None;
                vec![AppAction::OpenPicker(PickerKind::Provider)]
            }
            KeyCode::Char('r' | 'R') | KeyCode::Esc | KeyCode::Enter => {
                self.usage_limit_notice = None;
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    pub(super) fn handle_picker_key(&mut self, key: KeyEvent) -> Vec<AppAction> {
        match key.code {
            KeyCode::Esc => {
                self.picker = None;
                Vec::new()
            }
            KeyCode::Up => {
                if let Some(picker) = &mut self.picker {
                    picker.move_up();
                }
                Vec::new()
            }
            KeyCode::Down => {
                if let Some(picker) = &mut self.picker {
                    picker.move_down();
                }
                Vec::new()
            }
            KeyCode::Enter => {
                let Some(picker) = self.picker.take() else {
                    return Vec::new();
                };
                let Some(choice) = picker.current().cloned() else {
                    return Vec::new();
                };
                match picker.kind {
                    PickerKind::Provider => ProviderId::parse(&choice.value)
                        .map_or_default(|provider| vec![AppAction::SwitchProvider(provider)]),
                    PickerKind::Profile => vec![AppAction::SwitchProfile(choice.value)],
                    PickerKind::Model => self.choose_model(&choice.value),
                    PickerKind::Mode => {
                        ChatMode::parse(&choice.value).map_or_default(|mode| self.choose_mode(mode))
                    }
                    PickerKind::Effort => self.choose_effort(&choice.value),
                }
            }
            _ => Vec::new(),
        }
    }

    pub(super) fn handle_prompt_key(&mut self, key: KeyEvent) -> Vec<AppAction> {
        if key.modifiers.contains(KeyModifiers::CONTROL)
            || key.modifiers.contains(KeyModifiers::ALT)
        {
            return Vec::new();
        }
        let Some(front) = self.prompts.front().cloned() else {
            return Vec::new();
        };
        // Any other key means the user is typing text: `y` in "why" must not approve.
        let navigates = matches!(
            key.code,
            KeyCode::Up | KeyCode::Down | KeyCode::PageUp | KeyCode::PageDown
        );
        if !navigates && (self.prompt_guard_active() || !answers_prompt(key.code, &front)) {
            self.prompt_shown_at = Some(Instant::now());
            return Vec::new();
        }
        match front {
            PendingPrompt::Permission(req) => self.handle_permission_key(key, &req),
            PendingPrompt::Plan(plan) => self.handle_plan_key(key, &plan),
        }
    }

    fn handle_permission_key(&mut self, key: KeyEvent, req: &PermissionRequest) -> Vec<AppAction> {
        let total = req.options.len() + 1;
        match key.code {
            KeyCode::Up => {
                self.prompt_cursor = self.prompt_cursor.saturating_sub(1);
                Vec::new()
            }
            KeyCode::Down => {
                if self.prompt_cursor + 1 < total {
                    self.prompt_cursor += 1;
                }
                Vec::new()
            }
            KeyCode::Esc | KeyCode::Char('n' | 'N') => self.answer_permission_deny(req),
            KeyCode::Char('y' | 'Y') => {
                parse_permission_choice("y", &req.options).map_or_default(|reply| {
                    self.finish_permission(req, reply_option_id(reply, &req.options))
                })
            }
            KeyCode::Char(ch) if ch.is_ascii_digit() => {
                let raw = ch.to_string();
                parse_permission_choice(&raw, &req.options).map_or_default(|reply| {
                    self.finish_permission(req, reply_option_id(reply, &req.options))
                })
            }
            KeyCode::Enter => {
                if let Some(option) = req.options.get(self.prompt_cursor) {
                    self.finish_permission(req, option.option_id.clone())
                } else {
                    self.answer_permission_deny(req)
                }
            }
            _ => Vec::new(),
        }
    }

    fn finish_permission(&mut self, req: &PermissionRequest, option_id: String) -> Vec<AppAction> {
        self.prompts.pop();
        self.focus_front_prompt();
        vec![AppAction::RespondPermission {
            request_id: req.request_id.clone(),
            option_id,
        }]
    }

    fn answer_permission_deny(&mut self, req: &PermissionRequest) -> Vec<AppAction> {
        let option_id = deny_option_id(&req.options);
        self.finish_permission(req, option_id)
    }

    fn handle_plan_key(&mut self, key: KeyEvent, plan: &AgentPlan) -> Vec<AppAction> {
        match key.code {
            KeyCode::Char('y' | 'Y') => self.answer_plan(plan, true),
            KeyCode::Esc | KeyCode::Char('n' | 'N') | KeyCode::Enter => {
                self.answer_plan(plan, false)
            }
            _ => Vec::new(),
        }
    }

    fn answer_plan(&mut self, plan: &AgentPlan, accepted: bool) -> Vec<AppAction> {
        self.prompts.pop();
        self.focus_front_prompt();
        let mut actions = vec![AppAction::RespondPlan {
            request_id: plan.request_id.clone(),
            accepted,
        }];
        if accepted {
            if self.has_agent_mode {
                actions.push(AppAction::LeavePlanMode);
            }
            if !self.is_working() && self.prompts.front().is_none() {
                self.start_turn();
                actions.push(AppAction::SendPrompt(String::from(PLAN_CONTINUE_PROMPT)));
            } else {
                self.plan_accepted = true;
            }
        }
        actions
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
