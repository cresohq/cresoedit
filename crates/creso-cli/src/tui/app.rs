//! Pure state and event reducer for the `creso` interactive TUI.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use creso_agents::{
    AgentEvent, ModelInfo, PLAN_CONTINUE_PROMPT, PermissionRequest, ProviderId, ToolCallInfo,
    ToolCallStatus, UsageSnapshot, extract_usage_limit_notice,
};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::composer::Composer;
use super::picker::{PickerKind, PickerState};
use crate::permissions::{auto_approve_option_id, deny_option_id, format_auto_approved_log};
use crate::prompts::{PendingPrompt, PromptQueue};
use crate::sanitize::{sanitize_line, sanitize_multiline};
use crate::switching::{HistoryTracker, detect_usage_limit, format_usage_summary};

/// Grace period after a prompt appears during which approval/deny keys are ignored so typing
/// cannot approve a command by accident.
pub(crate) const PROMPT_GUARD_DURATION: Duration = Duration::from_millis(350);

/// Built-in slash commands shown in the composer autocomplete popup.
pub(crate) const SLASH_COMMANDS: &[(&str, &str)] = &[
    ("/provider", "Switch provider (with history handoff)"),
    ("/profile", "Switch account profile"),
    ("/model", "Switch model for this chat"),
    ("/usage", "Show tokens and quota windows"),
    ("/cancel", "Cancel the active turn and deny open prompts"),
    ("/clear", "Clear the transcript view"),
    ("/thinking", "Toggle thinking block visibility (Ctrl+T)"),
    ("/help", "Show shortcuts and commands"),
    ("/quit", "Quit cleanly"),
];

/// A single entry displayed in the scrollable transcript pane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TranscriptItem {
    /// User message.
    User(String),
    /// Assistant prose (appended across `TextDelta` events).
    Assistant(String),
    /// Assistant thinking/reasoning text (toggleable).
    Thinking(String),
    /// Tool call row updated in place by `call_id`.
    Tool {
        call_id: String,
        label: String,
        status: ToolCallStatus,
    },
    /// Informational system notice.
    Notice(String),
    /// Recoverable or fatal error line.
    Error(String),
}

/// Side effect produced by [`TuiApp::handle_key`] or [`TuiApp::handle_agent_event`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AppAction {
    /// Send a prompt to the active agent session.
    SendPrompt(String),
    /// Cancel the active turn.
    CancelTurn,
    /// Answer a permission request.
    RespondPermission {
        request_id: String,
        option_id: String,
    },
    /// Answer a plan approval request.
    RespondPlan { request_id: String, accepted: bool },
    /// Leave plan mode (`mode = agent`).
    LeavePlanMode,
    /// Refresh usage/quota telemetry from the active session.
    RefreshUsage,
    /// Open the `/provider`, `/profile`, or `/model` picker popup.
    OpenPicker(PickerKind),
    /// Switch to another provider (spawns a new session with history handoff).
    SwitchProvider(ProviderId),
    /// Switch to another profile on the active provider.
    SwitchProfile(String),
    /// Switch the active model live via `set_config_option`.
    SwitchModel(String),
    /// Exit the TUI cleanly and shut down the agent.
    Quit,
}

/// Metadata shown in the TUI header and status bar.
#[derive(Debug, Clone)]
pub(crate) struct SessionMeta {
    pub(crate) provider: ProviderId,
    pub(crate) profile: String,
    pub(crate) model: String,
    pub(crate) cwd: String,
}

/// Complete state of the interactive TUI.
#[derive(Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "UI flags represent independent display/lifecycle states"
)]
pub(crate) struct TuiApp {
    pub(crate) meta: SessionMeta,
    pub(crate) items: Vec<TranscriptItem>,
    tool_index: HashMap<String, usize>,
    pub(crate) prompts: PromptQueue,
    pub(crate) prompt_cursor: usize,
    pub(crate) prompt_scroll: usize,
    pub(crate) prompt_shown_at: Option<Instant>,
    pub(crate) picker: Option<PickerState>,
    pub(crate) composer: Composer,
    pub(crate) slash_selected: usize,
    pub(crate) scroll_from_bottom: usize,
    pub(crate) connected: bool,
    pub(crate) turn_started_at: Option<Instant>,
    pub(crate) last_turn_duration: Option<Duration>,
    pub(crate) show_thinking: bool,
    pub(crate) plan_accepted: bool,
    pub(crate) has_agent_mode: bool,
    pub(crate) exited: bool,
    pub(crate) failure: Option<String>,
    pub(crate) spinner_tick: usize,
    pub(crate) skip_permissions: bool,
    pub(crate) models: Vec<ModelInfo>,
    pub(crate) usage: Option<UsageSnapshot>,
    pub(crate) usage_limit_notice: Option<String>,
    pub(crate) history: HistoryTracker,
    last_assistant_buf: String,
}

impl TuiApp {
    /// Creates a fresh TUI state for `meta`.
    pub(crate) fn new(meta: SessionMeta) -> Self {
        Self {
            meta,
            items: Vec::new(),
            tool_index: HashMap::new(),
            prompts: PromptQueue::default(),
            prompt_cursor: 0,
            prompt_scroll: 0,
            prompt_shown_at: None,
            picker: None,
            composer: Composer::default(),
            slash_selected: 0,
            scroll_from_bottom: 0,
            connected: false,
            turn_started_at: None,
            last_turn_duration: None,
            show_thinking: true,
            plan_accepted: false,
            has_agent_mode: false,
            exited: false,
            failure: None,
            spinner_tick: 0,
            skip_permissions: false,
            models: Vec::new(),
            usage: None,
            usage_limit_notice: None,
            history: HistoryTracker::default(),
            last_assistant_buf: String::new(),
        }
    }

    /// Returns `true` when a turn is currently running.
    pub(crate) const fn is_working(&self) -> bool {
        self.turn_started_at.is_some()
    }

    /// Whether an answer is running or a request waits for the user.
    pub(crate) fn is_busy(&self) -> bool {
        self.is_working() || self.prompts.front().is_some()
    }

    /// Advances the spinner animation counter.
    pub(crate) const fn tick(&mut self) {
        self.spinner_tick = self.spinner_tick.wrapping_add(1);
    }

    /// Returns slash commands matching the current composer prefix, if any.
    pub(crate) fn matching_slash_commands(&self) -> Vec<(&'static str, &'static str)> {
        if self.prompts.front().is_some()
            || self.picker.is_some()
            || self.usage_limit_notice.is_some()
            || !self.composer.text.starts_with('/')
            || self.composer.text.contains([' ', '\n'])
        {
            return Vec::new();
        }
        let query = self.composer.text.to_ascii_lowercase();
        SLASH_COMMANDS
            .iter()
            .copied()
            .filter(|(cmd, _)| cmd.starts_with(&query))
            .collect()
    }

    /// Handles a bracketed paste string into the composer.
    pub(crate) fn handle_paste(&mut self, text: &str) {
        if self.prompts.front().is_some() || self.picker.is_some() {
            return;
        }
        self.composer.insert_paste(text);
        self.slash_selected = 0;
    }

    /// Updates session metadata after a completed provider/profile switch.
    pub(crate) fn reset_for_switch(
        &mut self,
        provider: ProviderId,
        profile_label: String,
        model: String,
    ) {
        self.meta.provider = provider;
        self.meta.profile = profile_label;
        self.meta.model = model;
        self.connected = false;
        self.models.clear();
        self.usage = None;
        self.usage_limit_notice = None;
        self.has_agent_mode = false;
        self.exited = false;
        self.failure = None;
        self.finish_turn();
        let _ = self.prompts.clear();
        self.items.push(TranscriptItem::Notice(format!(
            "Switched to {} ({}). Previous chat context will be handed off on your next message.",
            self.meta.provider.display_name(),
            self.meta.profile
        )));
    }

    /// Applies an [`AgentEvent`] to the transcript and session state.
    pub(crate) fn handle_agent_event(&mut self, event: &AgentEvent) -> Vec<AppAction> {
        let actions = Vec::new();
        match event {
            AgentEvent::Connected {
                remote_session_id,
                account_label,
                models,
                config_options,
                ..
            } => {
                self.connected = true;
                self.models.clone_from(models);
                self.has_agent_mode = config_options.iter().any(|opt| opt.id == "mode");
                let mut msg = format!("Connected (session {})", sanitize_line(remote_session_id));
                if let Some(label) = account_label.as_deref().filter(|s| !s.is_empty()) {
                    msg.push_str(" · ");
                    msg.push_str(&sanitize_line(label));
                }
                self.items.push(TranscriptItem::Notice(msg));
            }
            AgentEvent::TextDelta { delta, .. } => self.push_text(delta),
            AgentEvent::ThinkingDelta { delta, .. } => self.push_thinking(delta),
            AgentEvent::ToolCallUpdated { tool_call, .. } => self.update_tool(tool_call),
            AgentEvent::UsageUpdated { usage, .. } | AgentEvent::AccountUpdated { usage, .. } => {
                self.usage = Some(usage.clone());
            }
            AgentEvent::PermissionRequested { request, .. } => {
                return self.handle_permission_requested(request);
            }
            AgentEvent::PlanRequested { plan, .. } => {
                let was_empty = self.prompts.front().is_none();
                let _ = self.prompts.enqueue(PendingPrompt::Plan(plan.clone()));
                if was_empty {
                    self.focus_front_prompt();
                }
            }
            AgentEvent::TurnCompleted { stop_reason, .. } => {
                return self.handle_turn_completed(stop_reason.as_deref());
            }
            AgentEvent::Error { message, .. } => {
                self.finish_turn();
                let clean = sanitize_multiline(message);
                if let Some(notice) = detect_usage_limit(message) {
                    self.usage_limit_notice = Some(notice);
                } else if !self.connected && self.failure.is_none() {
                    self.failure = Some(sanitize_line(message));
                }
                self.items.push(TranscriptItem::Error(clean));
            }
            AgentEvent::Exited { exit_code, .. } => {
                self.finish_turn();
                self.exited = true;
                let _ = self.prompts.clear();
                match exit_code {
                    Some(code) if *code != 0 && self.failure.is_none() => {
                        self.failure = Some(format!("agent exited with code {code}"));
                    }
                    None if !self.connected && self.failure.is_none() => {
                        self.failure = Some(String::from("agent failed to start"));
                    }
                    _ => {}
                }
                let msg = exit_code.as_ref().map_or_else(
                    || String::from("Agent exited."),
                    |code| format!("Agent exited (code {code})."),
                );
                self.items.push(TranscriptItem::Notice(msg));
            }
            AgentEvent::SteerFinished { .. }
            | AgentEvent::TitleUpdated { .. }
            | AgentEvent::TodosUpdated { .. }
            | AgentEvent::AcpPlanUpdated { .. }
            | AgentEvent::ConfigOptionsUpdated { .. }
            | AgentEvent::CommandsUpdated { .. }
            | AgentEvent::CodexCheckpointRecorded { .. }
            | AgentEvent::AutonomousTurnStarted { .. }
            | AgentEvent::BackgroundTaskUpdated { .. }
            | AgentEvent::WakeupChanged { .. } => {}
        }
        actions
    }

    fn handle_permission_requested(&mut self, request: &PermissionRequest) -> Vec<AppAction> {
        if self.skip_permissions
            && let Some(option_id) = auto_approve_option_id(request)
        {
            self.items
                .push(TranscriptItem::Notice(format_auto_approved_log(request)));
            return vec![AppAction::RespondPermission {
                request_id: request.request_id.clone(),
                option_id,
            }];
        }
        let was_empty = self.prompts.front().is_none();
        let _ = self
            .prompts
            .enqueue(PendingPrompt::Permission(request.clone()));
        if was_empty {
            self.focus_front_prompt();
        }
        Vec::new()
    }

    /// Processes a single keyboard event and returns actions for the runtime loop.
    pub(crate) fn handle_key(&mut self, key: KeyEvent) -> Vec<AppAction> {
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            match key.code {
                KeyCode::Char('c') => return vec![AppAction::Quit],
                KeyCode::Char('d')
                    if self.composer.is_empty()
                        && self.prompts.front().is_none()
                        && self.picker.is_none() =>
                {
                    return vec![AppAction::Quit];
                }
                KeyCode::Char('t') => {
                    self.show_thinking = !self.show_thinking;
                    return Vec::new();
                }
                KeyCode::Char('l') => {
                    self.items.clear();
                    self.tool_index.clear();
                    self.scroll_from_bottom = 0;
                    return Vec::new();
                }
                KeyCode::Char('a') if self.prompts.front().is_none() => {
                    self.composer.move_home();
                    return Vec::new();
                }
                KeyCode::Char('e') if self.prompts.front().is_none() => {
                    self.composer.move_end();
                    return Vec::new();
                }
                KeyCode::Char('w') if self.prompts.front().is_none() => {
                    self.composer.delete_prev_word();
                    self.slash_selected = 0;
                    return Vec::new();
                }
                _ => {
                    // Never let unhandled Ctrl+key combos type literal characters or approve prompts.
                    return Vec::new();
                }
            }
        }

        if self.prompts.front().is_some() {
            match key.code {
                KeyCode::PageUp => {
                    self.prompt_scroll = self.prompt_scroll.saturating_sub(5);
                    return Vec::new();
                }
                KeyCode::PageDown => {
                    self.prompt_scroll = self.prompt_scroll.saturating_add(5);
                    return Vec::new();
                }
                _ => return self.handle_prompt_key(key),
            }
        }

        match key.code {
            KeyCode::PageUp => {
                self.scroll_from_bottom = self.scroll_from_bottom.saturating_add(10);
                return Vec::new();
            }
            KeyCode::PageDown => {
                self.scroll_from_bottom = self.scroll_from_bottom.saturating_sub(10);
                return Vec::new();
            }
            _ => {}
        }

        if self.picker.is_some() {
            return self.handle_picker_key(key);
        }
        if self.usage_limit_notice.is_some() {
            return self.handle_limit_key(key);
        }
        self.handle_composer_key(key)
    }

    pub(super) fn focus_front_prompt(&mut self) {
        self.prompt_scroll = 0;
        self.prompt_shown_at = Some(Instant::now());
        self.prompt_cursor = match self.prompts.front() {
            // Default selection is always Deny (the row right after the provider options).
            Some(PendingPrompt::Permission(req)) => req.options.len(),
            _ => 0,
        };
    }

    pub(super) fn prompt_guard_active(&self) -> bool {
        self.prompt_shown_at
            .is_some_and(|shown| shown.elapsed() < PROMPT_GUARD_DURATION)
    }

    fn handle_limit_key(&mut self, key: KeyEvent) -> Vec<AppAction> {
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

    fn handle_picker_key(&mut self, key: KeyEvent) -> Vec<AppAction> {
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
                    PickerKind::Model => vec![AppAction::SwitchModel(choice.value)],
                }
            }
            _ => Vec::new(),
        }
    }

    fn handle_composer_key(&mut self, key: KeyEvent) -> Vec<AppAction> {
        let matches = self.matching_slash_commands();
        match key.code {
            KeyCode::Esc if self.is_working() => self.cancel_all(),
            KeyCode::Tab if !matches.is_empty() => {
                if let Some((cmd, _)) = matches.get(self.slash_selected) {
                    self.composer.set_text((*cmd).to_owned());
                }
                Vec::new()
            }
            KeyCode::Up if !matches.is_empty() => {
                self.slash_selected = self.slash_selected.saturating_sub(1);
                Vec::new()
            }
            KeyCode::Down if !matches.is_empty() => {
                if self.slash_selected + 1 < matches.len() {
                    self.slash_selected += 1;
                }
                Vec::new()
            }
            KeyCode::Up => {
                self.composer.history_prev();
                Vec::new()
            }
            KeyCode::Down => {
                self.composer.history_next();
                Vec::new()
            }
            KeyCode::Left => {
                self.composer.move_left();
                Vec::new()
            }
            KeyCode::Right => {
                self.composer.move_right();
                Vec::new()
            }
            KeyCode::Home => {
                self.composer.move_home();
                Vec::new()
            }
            KeyCode::End => {
                self.composer.move_end();
                Vec::new()
            }
            KeyCode::Backspace => {
                self.composer.backspace();
                self.slash_selected = 0;
                Vec::new()
            }
            KeyCode::Delete => {
                self.composer.delete();
                self.slash_selected = 0;
                Vec::new()
            }
            KeyCode::Enter
                if key.modifiers.contains(KeyModifiers::SHIFT)
                    || key.modifiers.contains(KeyModifiers::ALT) =>
            {
                self.composer.insert_char('\n');
                Vec::new()
            }
            KeyCode::Enter => self.submit_composer(),
            KeyCode::Char(ch)
                if !key.modifiers.contains(KeyModifiers::CONTROL)
                    && !key.modifiers.contains(KeyModifiers::ALT) =>
            {
                self.composer.insert_char(ch);
                self.slash_selected = 0;
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    fn submit_composer(&mut self) -> Vec<AppAction> {
        let matches = self.matching_slash_commands();
        let override_text = (!matches.is_empty() && self.composer.text != "/")
            .then(|| {
                matches
                    .get(self.slash_selected)
                    .map(|(cmd, _)| (*cmd).to_owned())
            })
            .flatten();
        let raw = self.composer.take_and_record(override_text);
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Vec::new();
        }
        self.slash_selected = 0;
        self.scroll_from_bottom = 0;

        if let Some(arg) = trimmed.strip_prefix("/provider") {
            return parse_provider_command(arg);
        }
        if let Some(arg) = trimmed.strip_prefix("/profile") {
            let name = arg.trim();
            return if name.is_empty() {
                vec![AppAction::OpenPicker(PickerKind::Profile)]
            } else {
                vec![AppAction::SwitchProfile(name.to_owned())]
            };
        }
        if let Some(arg) = trimmed.strip_prefix("/model") {
            let id = arg.trim();
            return if id.is_empty() {
                vec![AppAction::OpenPicker(PickerKind::Model)]
            } else {
                vec![AppAction::SwitchModel(id.to_owned())]
            };
        }

        match trimmed {
            "/quit" | "/exit" => vec![AppAction::Quit],
            "/cancel" => self.cancel_all(),
            "/usage" => {
                let summary = self.usage.as_ref().map_or_else(
                    || String::from("Usage: refreshing quota telemetry…"),
                    format_usage_summary,
                );
                self.items.push(TranscriptItem::Notice(summary));
                vec![AppAction::RefreshUsage]
            }
            "/clear" => {
                self.items.clear();
                self.tool_index.clear();
                self.history.clear();
                Vec::new()
            }
            "/thinking" => {
                self.show_thinking = !self.show_thinking;
                let state = if self.show_thinking {
                    "shown"
                } else {
                    "hidden"
                };
                self.items
                    .push(TranscriptItem::Notice(format!("Thinking blocks {state}.")));
                Vec::new()
            }
            "/help" => {
                self.items.push(TranscriptItem::Notice(String::from(
                    "Commands: /provider, /profile, /model, /usage, /cancel, /clear, /thinking, /help, /quit",
                )));
                Vec::new()
            }
            _ => {
                self.items.push(TranscriptItem::User(raw.clone()));
                // Build handoff BEFORE recording the new message so it isn't sent twice.
                let wire = self.history.prepare_wire_prompt(&raw);
                self.history.record_user(raw);
                self.start_turn();
                vec![AppAction::SendPrompt(wire)]
            }
        }
    }

    pub(crate) fn cancel_all(&mut self) -> Vec<AppAction> {
        let mut actions = Vec::new();
        while let Some(prompt) = self.prompts.pop() {
            match prompt {
                PendingPrompt::Permission(req) => actions.push(AppAction::RespondPermission {
                    request_id: req.request_id,
                    option_id: deny_option_id(&req.options),
                }),
                PendingPrompt::Plan(plan) => actions.push(AppAction::RespondPlan {
                    request_id: plan.request_id,
                    accepted: false,
                }),
            }
        }
        self.plan_accepted = false;
        self.finish_turn();
        self.items
            .push(TranscriptItem::Notice(String::from("Cancelled.")));
        actions.push(AppAction::CancelTurn);
        actions
    }

    fn handle_turn_completed(&mut self, stop_reason: Option<&str>) -> Vec<AppAction> {
        let mut actions = Vec::new();
        self.finish_turn();
        let reply = std::mem::take(&mut self.last_assistant_buf);
        // Some CLIs report a reached limit as a normal reply instead of an error.
        if let Some(notice) = extract_usage_limit_notice(&reply) {
            self.usage_limit_notice = Some(notice.trim().to_owned());
        }
        self.history.record_assistant(self.meta.provider, reply);
        if self.prompts.clear_permissions() {
            self.items.push(TranscriptItem::Notice(String::from(
                "Pending permission prompt closed (turn ended).",
            )));
        }
        if let Some(reason) = stop_reason
            && reason != "end_turn"
        {
            self.items.push(TranscriptItem::Notice(format!(
                "Turn ended: {}",
                sanitize_line(reason)
            )));
        }
        if self.plan_accepted && self.prompts.front().is_none() {
            self.plan_accepted = false;
            self.start_turn();
            actions.push(AppAction::SendPrompt(String::from(PLAN_CONTINUE_PROMPT)));
        }
        actions
    }

    pub(super) fn start_turn(&mut self) {
        self.turn_started_at = Some(Instant::now());
        self.last_turn_duration = None;
        self.last_assistant_buf.clear();
    }

    fn finish_turn(&mut self) {
        if let Some(started) = self.turn_started_at.take() {
            self.last_turn_duration = Some(started.elapsed());
        }
    }

    fn push_text(&mut self, delta: &str) {
        let clean = sanitize_multiline(delta);
        if clean.is_empty() {
            return;
        }
        self.last_assistant_buf.push_str(&clean);
        if let Some(TranscriptItem::Assistant(buf)) = self.items.last_mut() {
            buf.push_str(&clean);
        } else {
            self.items.push(TranscriptItem::Assistant(clean));
        }
    }

    fn push_thinking(&mut self, delta: &str) {
        let clean = sanitize_multiline(delta);
        if clean.is_empty() {
            return;
        }
        if let Some(TranscriptItem::Thinking(buf)) = self.items.last_mut() {
            buf.push_str(&clean);
        } else {
            self.items.push(TranscriptItem::Thinking(clean));
        }
    }

    fn update_tool(&mut self, tool: &ToolCallInfo) {
        let raw_label = if tool.summary.trim().is_empty() {
            tool.name.trim()
        } else {
            tool.summary.trim()
        };
        let clean_label = sanitize_line(raw_label);
        if let Some(&idx) = self.tool_index.get(&tool.call_id)
            && let Some(TranscriptItem::Tool { label, status, .. }) = self.items.get_mut(idx)
        {
            if !clean_label.is_empty() {
                *label = clean_label;
            }
            *status = tool.status;
            return;
        }
        if clean_label.is_empty() {
            return;
        }
        let idx = self.items.len();
        self.items.push(TranscriptItem::Tool {
            call_id: tool.call_id.clone(),
            label: clean_label,
            status: tool.status,
        });
        if matches!(
            tool.status,
            ToolCallStatus::Pending | ToolCallStatus::Running
        ) {
            self.tool_index.insert(tool.call_id.clone(), idx);
        }
    }
}

fn parse_provider_command(arg: &str) -> Vec<AppAction> {
    let trimmed = arg.trim();
    if trimmed.is_empty() {
        return vec![AppAction::OpenPicker(PickerKind::Provider)];
    }
    ProviderId::parse(trimmed).map_or_else(
        || vec![AppAction::OpenPicker(PickerKind::Provider)],
        |provider| vec![AppAction::SwitchProvider(provider)],
    )
}
