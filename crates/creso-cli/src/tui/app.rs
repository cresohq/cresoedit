//! Pure state and event reducer for the `creso` interactive TUI.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use creso_agents::{
    AgentEvent, AgentPlan, PLAN_CONTINUE_PROMPT, PermissionOptionKind, PermissionRequest,
    ProviderId, ToolCallInfo, ToolCallStatus,
};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::permissions::{deny_option_id, parse_permission_choice, reply_option_id};
use crate::prompts::{PendingPrompt, PromptQueue};
use crate::sanitize::{sanitize_line, sanitize_multiline};

/// Grace period after a prompt appears during which approval/deny keys are ignored so typing
/// cannot approve a command by accident.
pub(crate) const PROMPT_GUARD_DURATION: Duration = Duration::from_millis(350);

/// Built-in slash commands shown in the composer autocomplete popup.
pub(crate) const SLASH_COMMANDS: &[(&str, &str)] = &[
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
    pub(crate) composer: String,
    pub(crate) cursor: usize,
    history: Vec<String>,
    history_index: Option<usize>,
    history_draft: String,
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
            composer: String::new(),
            cursor: 0,
            history: Vec::new(),
            history_index: None,
            history_draft: String::new(),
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
        }
    }

    /// Returns `true` when a turn is currently running.
    pub(crate) const fn is_working(&self) -> bool {
        self.turn_started_at.is_some()
    }

    /// Advances the spinner animation counter.
    pub(crate) const fn tick(&mut self) {
        self.spinner_tick = self.spinner_tick.wrapping_add(1);
    }

    /// Returns slash commands matching the current composer prefix, if any.
    pub(crate) fn matching_slash_commands(&self) -> Vec<(&'static str, &'static str)> {
        if self.prompts.front().is_some() || !self.composer.starts_with('/') {
            return Vec::new();
        }
        if self.composer.contains([' ', '\n']) {
            return Vec::new();
        }
        let query = self.composer.to_ascii_lowercase();
        SLASH_COMMANDS
            .iter()
            .copied()
            .filter(|(cmd, _)| cmd.starts_with(&query))
            .collect()
    }

    /// Handles a bracketed paste string into the composer (ignored while an approval is open).
    pub(crate) fn handle_paste(&mut self, text: &str) {
        if self.prompts.front().is_some() {
            return;
        }
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        self.composer.insert_str(self.cursor, &normalized);
        self.cursor += normalized.len();
        self.slash_selected = 0;
    }

    /// Applies an [`AgentEvent`] to the transcript and session state.
    pub(crate) fn handle_agent_event(&mut self, event: &AgentEvent) -> Vec<AppAction> {
        let mut actions = Vec::new();
        match event {
            AgentEvent::Connected {
                remote_session_id,
                account_label,
                config_options,
                ..
            } => {
                self.connected = true;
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
            AgentEvent::PermissionRequested { request, .. } => {
                let was_empty = self.prompts.front().is_none();
                let _ = self
                    .prompts
                    .enqueue(PendingPrompt::Permission(request.clone()));
                if was_empty {
                    self.focus_front_prompt();
                }
            }
            AgentEvent::PlanRequested { plan, .. } => {
                let was_empty = self.prompts.front().is_none();
                let _ = self.prompts.enqueue(PendingPrompt::Plan(plan.clone()));
                if was_empty {
                    self.focus_front_prompt();
                }
            }
            AgentEvent::TurnCompleted { stop_reason, .. } => {
                self.finish_turn();
                if self.prompts.clear_permissions() {
                    self.items.push(TranscriptItem::Notice(String::from(
                        "Pending permission prompt closed (turn ended).",
                    )));
                }
                if let Some(reason) = stop_reason.as_deref()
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
            }
            AgentEvent::Error { message, .. } => {
                self.finish_turn();
                if !self.connected && self.failure.is_none() {
                    self.failure = Some(sanitize_line(message));
                }
                self.items
                    .push(TranscriptItem::Error(sanitize_multiline(message)));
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
            | AgentEvent::UsageUpdated { .. }
            | AgentEvent::AccountUpdated { .. }
            | AgentEvent::CodexCheckpointRecorded { .. }
            | AgentEvent::AutonomousTurnStarted { .. }
            | AgentEvent::BackgroundTaskUpdated { .. }
            | AgentEvent::WakeupChanged { .. } => {}
        }
        actions
    }

    /// Processes a single keyboard event and returns actions for the runtime loop.
    pub(crate) fn handle_key(&mut self, key: KeyEvent) -> Vec<AppAction> {
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            match key.code {
                KeyCode::Char('c') => {
                    return vec![AppAction::Quit];
                }
                KeyCode::Char('d')
                    if self.composer.is_empty() && self.prompts.front().is_none() =>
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
                    self.cursor = 0;
                    return Vec::new();
                }
                KeyCode::Char('e') if self.prompts.front().is_none() => {
                    self.cursor = self.composer.len();
                    return Vec::new();
                }
                KeyCode::Char('w') if self.prompts.front().is_none() => {
                    self.delete_prev_word();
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

        self.handle_composer_key(key)
    }

    fn focus_front_prompt(&mut self) {
        self.prompt_scroll = 0;
        self.prompt_shown_at = Some(Instant::now());
        self.prompt_cursor = match self.prompts.front() {
            // Default selection is always Deny (the row right after the provider options).
            Some(PendingPrompt::Permission(req)) => req.options.len(),
            _ => 0,
        };
    }

    fn prompt_guard_active(&self) -> bool {
        self.prompt_shown_at
            .is_some_and(|shown| shown.elapsed() < PROMPT_GUARD_DURATION)
    }

    fn delete_prev_word(&mut self) {
        if self.cursor == 0 {
            return;
        }
        let head = self.composer.get(..self.cursor).unwrap_or("");
        let trimmed_len = head.trim_end().len();
        let word_start = head
            .get(..trimmed_len)
            .and_then(|s| s.rfind(char::is_whitespace).map(|idx| idx + 1))
            .unwrap_or(0);
        self.composer.replace_range(word_start..self.cursor, "");
        self.cursor = word_start;
        self.slash_selected = 0;
    }

    fn handle_prompt_key(&mut self, key: KeyEvent) -> Vec<AppAction> {
        if key.modifiers.contains(KeyModifiers::CONTROL)
            || key.modifiers.contains(KeyModifiers::ALT)
        {
            return Vec::new();
        }
        let Some(front) = self.prompts.front().cloned() else {
            return Vec::new();
        };
        match front {
            PendingPrompt::Permission(req) => self.handle_permission_key(key, &req),
            PendingPrompt::Plan(plan) => self.handle_plan_key(key, &plan),
        }
    }

    fn handle_permission_key(&mut self, key: KeyEvent, req: &PermissionRequest) -> Vec<AppAction> {
        let total = req.options.len() + 1; // +1 for explicit Deny row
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
            KeyCode::Esc | KeyCode::Char('n' | 'N') => {
                if self.prompt_guard_active() {
                    return Vec::new();
                }
                self.answer_permission_deny(req)
            }
            KeyCode::Char('y' | 'Y') => {
                if self.prompt_guard_active() {
                    return Vec::new();
                }
                if let Some(reply) = parse_permission_choice("y", &req.options) {
                    let option_id = reply_option_id(reply, &req.options);
                    self.prompts.pop();
                    self.focus_front_prompt();
                    vec![AppAction::RespondPermission {
                        request_id: req.request_id.clone(),
                        option_id,
                    }]
                } else {
                    Vec::new()
                }
            }
            KeyCode::Char(ch) if ch.is_ascii_digit() => {
                if self.prompt_guard_active() {
                    return Vec::new();
                }
                let s = ch.to_string();
                if let Some(reply) = parse_permission_choice(&s, &req.options) {
                    let option_id = reply_option_id(reply, &req.options);
                    self.prompts.pop();
                    self.focus_front_prompt();
                    vec![AppAction::RespondPermission {
                        request_id: req.request_id.clone(),
                        option_id,
                    }]
                } else {
                    Vec::new()
                }
            }
            KeyCode::Enter => {
                if self.prompt_guard_active() {
                    return Vec::new();
                }
                if let Some(option) = req.options.get(self.prompt_cursor) {
                    let option_id = option.option_id.clone();
                    self.prompts.pop();
                    self.focus_front_prompt();
                    vec![AppAction::RespondPermission {
                        request_id: req.request_id.clone(),
                        option_id,
                    }]
                } else {
                    self.answer_permission_deny(req)
                }
            }
            _ => Vec::new(),
        }
    }

    fn answer_permission_deny(&mut self, req: &PermissionRequest) -> Vec<AppAction> {
        let option_id = deny_option_id(&req.options);
        self.prompts.pop();
        self.focus_front_prompt();
        let _ = PermissionOptionKind::RejectOnce;
        vec![AppAction::RespondPermission {
            request_id: req.request_id.clone(),
            option_id,
        }]
    }

    fn handle_plan_key(&mut self, key: KeyEvent, plan: &AgentPlan) -> Vec<AppAction> {
        if self.prompt_guard_active() {
            return Vec::new();
        }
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

    fn handle_composer_key(&mut self, key: KeyEvent) -> Vec<AppAction> {
        let matches = self.matching_slash_commands();
        match key.code {
            KeyCode::Esc if self.is_working() => self.cancel_all(),
            KeyCode::Tab if !matches.is_empty() => {
                if let Some((cmd, _)) = matches.get(self.slash_selected) {
                    self.composer = (*cmd).to_owned();
                    self.cursor = self.composer.len();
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
                self.history_prev();
                Vec::new()
            }
            KeyCode::Down => {
                self.history_next();
                Vec::new()
            }
            KeyCode::Left => {
                self.cursor = prev_char_boundary(&self.composer, self.cursor);
                Vec::new()
            }
            KeyCode::Right => {
                self.cursor = next_char_boundary(&self.composer, self.cursor);
                Vec::new()
            }
            KeyCode::Home => {
                self.cursor = 0;
                Vec::new()
            }
            KeyCode::End => {
                self.cursor = self.composer.len();
                Vec::new()
            }
            KeyCode::Backspace => {
                if self.cursor > 0 {
                    let prev = prev_char_boundary(&self.composer, self.cursor);
                    self.composer.replace_range(prev..self.cursor, "");
                    self.cursor = prev;
                    self.slash_selected = 0;
                }
                Vec::new()
            }
            KeyCode::Delete => {
                if self.cursor < self.composer.len() {
                    let next = next_char_boundary(&self.composer, self.cursor);
                    self.composer.replace_range(self.cursor..next, "");
                    self.slash_selected = 0;
                }
                Vec::new()
            }
            KeyCode::Enter
                if key.modifiers.contains(KeyModifiers::SHIFT)
                    || key.modifiers.contains(KeyModifiers::ALT) =>
            {
                self.composer.insert(self.cursor, '\n');
                self.cursor += 1;
                Vec::new()
            }
            KeyCode::Enter => self.submit_composer(),
            KeyCode::Char(ch)
                if !key.modifiers.contains(KeyModifiers::CONTROL)
                    && !key.modifiers.contains(KeyModifiers::ALT) =>
            {
                self.composer.insert(self.cursor, ch);
                self.cursor += ch.len_utf8();
                self.slash_selected = 0;
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    fn submit_composer(&mut self) -> Vec<AppAction> {
        let matches = self.matching_slash_commands();
        let raw = if !matches.is_empty() && self.composer != "/" {
            if let Some((cmd, _)) = matches.get(self.slash_selected) {
                (*cmd).to_owned()
            } else {
                self.composer.clone()
            }
        } else {
            self.composer.clone()
        };
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Vec::new();
        }
        self.composer.clear();
        self.cursor = 0;
        self.slash_selected = 0;
        self.history_index = None;
        self.history_draft.clear();
        if self.history.last().map(String::as_str) != Some(trimmed) {
            self.history.push(trimmed.to_owned());
        }
        self.scroll_from_bottom = 0;

        match trimmed {
            "/quit" | "/exit" => vec![AppAction::Quit],
            "/cancel" => self.cancel_all(),
            "/clear" => {
                self.items.clear();
                self.tool_index.clear();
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
                    "Commands: /cancel, /clear, /thinking, /help, /quit · Keys: Enter send, Shift/Alt+Enter newline, Ctrl+T thinking, Ctrl+L clear, PgUp/PgDn scroll, Esc cancel, Ctrl+C quit",
                )));
                Vec::new()
            }
            _ => {
                self.items.push(TranscriptItem::User(raw.clone()));
                self.start_turn();
                vec![AppAction::SendPrompt(raw)]
            }
        }
    }

    pub(crate) fn cancel_all(&mut self) -> Vec<AppAction> {
        let mut actions = Vec::new();
        while let Some(prompt) = self.prompts.pop() {
            match prompt {
                PendingPrompt::Permission(req) => {
                    actions.push(AppAction::RespondPermission {
                        request_id: req.request_id,
                        option_id: deny_option_id(&req.options),
                    });
                }
                PendingPrompt::Plan(plan) => {
                    actions.push(AppAction::RespondPlan {
                        request_id: plan.request_id,
                        accepted: false,
                    });
                }
            }
        }
        self.plan_accepted = false;
        self.finish_turn();
        self.items
            .push(TranscriptItem::Notice(String::from("Cancelled.")));
        actions.push(AppAction::CancelTurn);
        actions
    }

    fn start_turn(&mut self) {
        self.turn_started_at = Some(Instant::now());
        self.last_turn_duration = None;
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

    fn history_prev(&mut self) {
        if self.history.is_empty() {
            return;
        }
        let next = match self.history_index {
            None => {
                self.history_draft.clone_from(&self.composer);
                self.history.len().saturating_sub(1)
            }
            Some(0) => 0,
            Some(i) => i - 1,
        };
        self.history_index = Some(next);
        if let Some(entry) = self.history.get(next) {
            self.composer.clone_from(entry);
            self.cursor = self.composer.len();
        }
    }

    fn history_next(&mut self) {
        let Some(idx) = self.history_index else {
            return;
        };
        if idx + 1 >= self.history.len() {
            self.history_index = None;
            self.composer = std::mem::take(&mut self.history_draft);
            self.cursor = self.composer.len();
        } else {
            let next = idx + 1;
            self.history_index = Some(next);
            if let Some(entry) = self.history.get(next) {
                self.composer.clone_from(entry);
                self.cursor = self.composer.len();
            }
        }
    }
}

fn prev_char_boundary(s: &str, idx: usize) -> usize {
    s.get(..idx)
        .and_then(|head| head.char_indices().next_back().map(|(pos, _)| pos))
        .unwrap_or(0)
}

fn next_char_boundary(s: &str, idx: usize) -> usize {
    s.get(idx..)
        .and_then(|tail| tail.chars().next().map(|ch| idx + ch.len_utf8()))
        .unwrap_or(s.len())
}
