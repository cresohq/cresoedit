//! Pure state and event reducer for the `cresocli` interactive TUI.

use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};

use creso_agents::{
    AgentCommand, AgentEvent, PLAN_CONTINUE_PROMPT, PermissionRequest, ProviderId, ToolCallInfo,
    ToolCallStatus, UsageSnapshot, extract_usage_limit_notice,
};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::composer::Composer;
use super::input::{Choices, ProjectFiles, SuggestState};
use super::picker::{PickerKind, PickerState};
use super::transcript::TranscriptView;
use crate::chat_settings::{ChatMode, ChatSettings, Outcome, SettingChange};
use crate::commands::is_normal_end;
use crate::events::has_agent_mode;
use crate::permissions::{auto_approve_option_id, deny_option_id, format_auto_approved_log};
use crate::prompts::{PendingPrompt, PromptQueue};
use crate::sanitize::{sanitize_line, sanitize_multiline};
use crate::switching::{HistoryTracker, detect_usage_limit};
use crate::wording::for_terminal;

/// Grace period after a prompt appears during which approval/deny keys are ignored so typing
/// cannot approve a command by accident.
pub(crate) const PROMPT_GUARD_DURATION: Duration = Duration::from_millis(350);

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
    /// Open the popup that lists the values of a command.
    OpenPicker(PickerKind),
    /// Switch to another provider (spawns a new session with history handoff).
    SwitchProvider(ProviderId),
    /// Switch to another profile on the active provider.
    SwitchProfile(String),
    /// Tell the agent about a new mode, model, or effort.
    ChangeSettings(Vec<SettingChange>),
    /// Read the project's files for the `@` suggestions.
    ReadFiles,
    /// Toggle cross-provider subagent delegation for this chat.
    SetDelegation(bool),
    /// Print the current delegated subagent summary (`/agents`).
    ShowAgents,
    /// Exit the TUI cleanly and shut down the agent.
    Quit,
}

/// Metadata shown in the TUI header and status bar.
#[derive(Debug, Clone)]
pub(crate) struct SessionMeta {
    pub(crate) provider: ProviderId,
    pub(crate) profile: String,
    /// Model the session was asked to start with.
    pub(crate) model: Option<String>,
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
    pub(crate) suggest: SuggestState,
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
    /// Mode, model, and effort of the chat.
    pub(crate) settings: ChatSettings,
    /// A mode chosen while a request was open.
    pub(crate) deferred_mode: Option<ChatMode>,
    /// Messages that wait until the settings chosen before the connection apply.
    pub(super) held: Vec<String>,
    /// Commands and skills the agent reported.
    pub(super) agent_commands: Vec<AgentCommand>,
    pub(crate) choices: Choices,
    pub(super) files: ProjectFiles,
    /// The formatted transcript.
    pub(crate) view: TranscriptView,
    pub(crate) usage: Option<UsageSnapshot>,
    pub(crate) usage_limit_notice: Option<String>,
    pub(crate) history: HistoryTracker,
    pub(crate) delegation_enabled: bool,
    pub(crate) active_subagents: usize,
    last_assistant_buf: String,
}

impl TuiApp {
    /// Creates a fresh TUI state for `meta`.
    pub(crate) fn new(meta: SessionMeta) -> Self {
        Self {
            settings: ChatSettings::new(meta.provider, ChatMode::Ask, None),
            meta,
            items: Vec::new(),
            tool_index: HashMap::new(),
            prompts: PromptQueue::default(),
            prompt_cursor: 0,
            prompt_scroll: 0,
            prompt_shown_at: None,
            picker: None,
            composer: Composer::default(),
            suggest: SuggestState::default(),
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
            deferred_mode: None,
            held: Vec::new(),
            agent_commands: Vec::new(),
            choices: Choices::default(),
            files: ProjectFiles::default(),
            view: TranscriptView::default(),
            usage: None,
            usage_limit_notice: None,
            history: HistoryTracker::default(),
            delegation_enabled: false,
            active_subagents: 0,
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

    /// Updates session metadata after a completed provider/profile switch.
    pub(crate) fn reset_for_switch(
        &mut self,
        provider: ProviderId,
        profile_label: String,
        model: Option<String>,
    ) {
        self.meta.provider = provider;
        self.meta.profile = profile_label;
        self.meta.model = model;
        self.connected = false;
        self.settings.switch_to(provider);
        self.agent_commands.clear();
        self.suggest.outdated();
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
        match event {
            AgentEvent::Connected {
                remote_session_id,
                account_label,
                models,
                config_options,
                ..
            } => {
                self.connected = true;
                self.has_agent_mode = has_agent_mode(config_options);
                let mut msg = format!("Connected (session {})", sanitize_line(remote_session_id));
                if let Some(label) = account_label.as_deref().filter(|s| !s.is_empty()) {
                    msg.push_str(" · ");
                    msg.push_str(&sanitize_line(label));
                }
                self.items.push(TranscriptItem::Notice(msg));
                let outcome = self.settings.connect(models, config_options);
                let mut actions = self.apply_settings(outcome);
                let held = std::mem::take(&mut self.held);
                actions.extend(held.into_iter().map(AppAction::SendPrompt));
                return actions;
            }
            AgentEvent::ConfigOptionsUpdated { options, .. } => {
                self.has_agent_mode = has_agent_mode(options);
                let outcome = self.settings.observe(options);
                return self.apply_settings(outcome);
            }
            AgentEvent::CommandsUpdated { commands, .. } => {
                self.agent_commands = commands.to_vec();
                self.suggest.outdated();
            }
            AgentEvent::TextDelta { delta, .. } => self.push_text(delta),
            AgentEvent::ThinkingDelta { delta, .. } => self.push_thinking(delta),
            AgentEvent::ToolCallUpdated { tool_call, .. } => self.update_tool(tool_call),
            AgentEvent::UsageUpdated { usage, .. } | AgentEvent::AccountUpdated { usage, .. } => {
                self.usage = Some(usage.clone());
            }
            AgentEvent::PermissionRequested { request, .. } => {
                return self.handle_permission_requested(request, false);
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
            AgentEvent::Error { message, .. } if self.settings.note_error(message) => {
                // A running answer goes on.
                self.suggest.outdated();
                let shown = sanitize_multiline(&for_terminal(message));
                self.items.push(TranscriptItem::Error(shown));
            }
            AgentEvent::Error { message, .. } => {
                self.finish_turn();
                let shown = for_terminal(message);
                let clean = sanitize_multiline(&shown);
                if let Some(notice) = detect_usage_limit(message) {
                    self.usage_limit_notice = Some(notice);
                } else if !self.connected && self.failure.is_none() {
                    self.failure = Some(sanitize_line(&shown));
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
            | AgentEvent::CodexCheckpointRecorded { .. }
            | AgentEvent::AutonomousTurnStarted { .. }
            | AgentEvent::BackgroundTaskUpdated { .. }
            | AgentEvent::WakeupChanged { .. } => {}
        }
        Vec::new()
    }

    /// Shows what follows from the agent's report and returns what it has to be told.
    fn apply_settings(&mut self, outcome: Outcome) -> Vec<AppAction> {
        self.suggest.outdated();
        for notice in outcome.notices {
            self.notice(notice);
        }
        if outcome.changes.is_empty() {
            return Vec::new();
        }
        vec![AppAction::ChangeSettings(outcome.changes)]
    }

    pub(super) fn handle_permission_requested(
        &mut self,
        request: &PermissionRequest,
        from_subagent: bool,
    ) -> Vec<AppAction> {
        if self.skip_permissions
            // Plans always ask.
            && !request.is_plan_approval()
            && let Some(option_id) = auto_approve_option_id(request)
        {
            self.items
                .push(TranscriptItem::Notice(format_auto_approved_log(request)));
            return vec![AppAction::RespondPermission {
                request_id: request.request_id.clone(),
                option_id,
            }];
        }
        let cwd = Path::new(&self.meta.cwd);
        if let Some(option_id) = self.settings.auto_answer(request, cwd, from_subagent) {
            return vec![AppAction::RespondPermission {
                request_id: request.request_id.clone(),
                option_id,
            }];
        }
        self.queue_permission(request);
        Vec::new()
    }

    /// Asks the user about `request`, after the prompts that wait already.
    pub(super) fn queue_permission(&mut self, request: &PermissionRequest) {
        let was_empty = self.prompts.front().is_none();
        let _ = self
            .prompts
            .enqueue(PendingPrompt::Permission(request.clone()));
        if was_empty {
            self.focus_front_prompt();
        }
    }

    /// Processes a single keyboard event and returns actions for the runtime loop.
    pub(crate) fn handle_key(&mut self, key: KeyEvent) -> Vec<AppAction> {
        let mut actions: Vec<AppAction> = self.refresh_suggestions().into_iter().collect();
        actions.extend(self.route_key(key));
        actions.extend(self.refresh_suggestions());
        actions
    }

    fn route_key(&mut self, key: KeyEvent) -> Vec<AppAction> {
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
                    self.clear_transcript();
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
                    return Vec::new();
                }
                _ => {
                    // Never let unhandled Ctrl+key combos type literal characters or approve prompts.
                    return Vec::new();
                }
            }
        }

        let shift_tab = key.code == KeyCode::BackTab
            || (key.code == KeyCode::Tab && key.modifiers.contains(KeyModifiers::SHIFT));
        if shift_tab && self.picker.is_none() {
            return self.cycle_mode();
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

    pub(super) fn clear_transcript(&mut self) {
        self.items.clear();
        self.tool_index.clear();
        self.view.clear();
        self.scroll_from_bottom = 0;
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
        self.held.clear();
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
            && !is_normal_end(reason)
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
