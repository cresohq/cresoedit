//! State of the `cresocli` interactive TUI and what follows from keys and from the chat.

use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};

use creso_agents::{
    AgentCommand, ToolCallStatus, extract_usage_limit_notice, last_non_empty_assistant_text,
};
use creso_chats_client::copy::ChatCopy;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::composer::Composer;
use super::input::{Choices, ProjectFiles, SuggestState};
use super::picker::{PickerKind, PickerState};
use super::transcript::TranscriptView;
use crate::chat_settings::ChatMode;
use crate::client::{Client, Delta, Event};
use crate::prompts::PendingPrompt;
use crate::sanitize::{sanitize_line, sanitize_multiline};
use crate::switching::{chat_entries, detect_usage_limit};

/// Grace period after a prompt appears during which approval/deny keys are ignored so typing
/// cannot approve a command by accident.
pub(crate) const PROMPT_GUARD_DURATION: Duration = Duration::from_millis(350);

/// A single entry displayed in the scrollable transcript pane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TranscriptItem {
    /// User message.
    User(String),
    /// Assistant prose, which grows while it comes in.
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

/// What the event loop has to do after a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AppAction {
    /// Open the popup that lists the values of a command.
    OpenPicker(PickerKind),
    /// Read the project's files for the `@` suggestions.
    ReadFiles,
    /// Exit the TUI cleanly. The agent goes on.
    Quit,
}

/// Complete state of the interactive TUI.
pub(crate) struct TuiApp {
    /// The chat that is shown.
    pub(crate) client: Client,
    /// Model a new chat was asked to start with.
    pub(crate) model: Option<String>,
    pub(crate) items: Vec<TranscriptItem>,
    tool_index: HashMap<String, usize>,
    pub(crate) prompt_cursor: usize,
    pub(crate) prompt_scroll: usize,
    pub(crate) prompt_shown_at: Option<Instant>,
    pub(crate) picker: Option<PickerState>,
    pub(crate) composer: Composer,
    pub(crate) suggest: SuggestState,
    pub(crate) scroll_from_bottom: usize,
    /// How high and wide the entries were when they were drawn last.
    pub(super) last_height: usize,
    pub(super) last_width: u16,
    pub(crate) show_thinking: bool,
    /// Why no chat can be shown at all.
    pub(crate) failure: Option<String>,
    has_shown_chat: bool,
    pub(crate) spinner_tick: usize,
    pub(crate) skip_permissions: bool,
    /// A mode chosen while a request was open.
    pub(crate) deferred_mode: Option<ChatMode>,
    pub(crate) choices: Choices,
    pub(super) files: ProjectFiles,
    /// The formatted transcript.
    pub(crate) view: TranscriptView,
    pub(crate) usage_limit_notice: Option<String>,
}

impl TuiApp {
    /// Creates a fresh TUI state for the chat of `client`.
    pub(crate) fn new(client: Client) -> Self {
        Self {
            client,
            model: None,
            items: Vec::new(),
            tool_index: HashMap::new(),
            prompt_cursor: 0,
            prompt_scroll: 0,
            prompt_shown_at: None,
            picker: None,
            composer: Composer::default(),
            suggest: SuggestState::default(),
            scroll_from_bottom: 0,
            last_height: 0,
            last_width: 0,
            show_thinking: true,
            failure: None,
            has_shown_chat: false,
            spinner_tick: 0,
            skip_permissions: false,
            deferred_mode: None,
            choices: Choices::default(),
            files: ProjectFiles::default(),
            view: TranscriptView::default(),
            usage_limit_notice: None,
        }
    }

    /// Returns `true` when a turn is currently running.
    pub(crate) fn is_working(&self) -> bool {
        self.client.is_working()
    }

    /// The folder the agent works in.
    pub(crate) fn folder(&self) -> &Path {
        let chat = self.client.chat();
        chat.map_or(&*self.client.place.folder, |chat| &*chat.cwd)
    }

    /// The commands and skills the agent reported.
    pub(crate) fn commands_of_agent(&self) -> &[AgentCommand] {
        let project = self.client.project();
        let chat = self.client.chat();
        project
            .zip(chat)
            .map_or(&[], |(project, chat)| project.commands(chat))
    }

    /// Advances the spinner animation counter.
    pub(crate) const fn tick(&mut self) {
        self.spinner_tick = self.spinner_tick.wrapping_add(1);
    }

    /// Shows what is new in the chat.
    pub(crate) fn follow_chat(&mut self) {
        loop {
            let events = self.client.take_events();
            if events.is_empty() {
                break;
            }
            for event in events {
                self.show(event);
            }
        }
        // After the requests that wait already, so the new mode does not answer them.
        self.apply_deferred_mode();
        self.suggest.outdated();
    }

    fn show(&mut self, event: Event) {
        match event {
            Event::Chat { opened, replaces } => {
                self.has_shown_chat = true;
                if replaces {
                    self.clear_transcript();
                    self.usage_limit_notice = None;
                    self.deferred_mode = None;
                }
                if let Some(title) = opened {
                    self.notice(format!("Chat: {}", sanitize_line(&title)));
                }
            }
            Event::Said { delta, .. } => self.show_delta(delta),
            Event::Echo(text) => self.items.push(TranscriptItem::User(text)),
            Event::Connected { session, account } => {
                let mut msg = format!("Connected (session {})", sanitize_line(&session));
                if let Some(label) = account.filter(|label| !label.is_empty()) {
                    msg.push_str(" · ");
                    msg.push_str(&sanitize_line(&label));
                }
                self.notice(msg);
            }
            Event::TurnEnded => {
                // Some CLIs report a reached limit as a normal reply instead of an error.
                let messages = self.client.chat().map(|chat| &*chat.messages);
                let reply = messages.and_then(last_non_empty_assistant_text);
                if let Some(notice) = reply.and_then(extract_usage_limit_notice) {
                    self.usage_limit_notice = Some(notice.trim().to_owned());
                }
            }
            Event::Prompts(synced) => {
                if synced.closed {
                    self.notice(String::from(
                        "A request is closed: it was answered elsewhere, or the turn ended.",
                    ));
                }
                if synced.front {
                    self.focus_front_prompt();
                }
            }
            Event::Allowed(what) => {
                self.notice(format!("[auto-approved] {}", sanitize_line(&what)));
            }
            Event::Notice(text) => self.notice(sanitize_multiline(&text)),
            Event::Error(text) => {
                if let Some(notice) = detect_usage_limit(&text) {
                    self.usage_limit_notice = Some(notice);
                }
                self.error(&text);
            }
            Event::Returned(text) => {
                if self.composer.is_empty() {
                    self.composer.set_text(text);
                } else {
                    self.error(&format!("Not sent: {text}"));
                }
            }
            Event::Chats(chats) if chats.is_empty() => {
                self.notice(String::from("This project has no saved chats yet."));
            }
            Event::Chats(chats) => {
                let list = PickerState::new(PickerKind::Chats, chat_entries(&chats));
                self.picker = Some(list);
            }
            Event::Failed(why) if self.has_shown_chat => {
                self.error(&why);
                self.notice(String::from(
                    "/new starts another chat, and /chats opens a saved one.",
                ));
            }
            Event::Failed(why) => self.failure = Some(why),
        }
    }

    fn show_delta(&mut self, delta: Delta) {
        match delta {
            Delta::StartOver => self.reset_transcript(),
            Delta::User(text) => {
                let text = sanitize_multiline(&text);
                self.items.push(TranscriptItem::User(text));
            }
            Delta::Note(text) => self.notice(sanitize_multiline(&text)),
            Delta::Thinking(text) => self.push_thinking(&text),
            Delta::Text(text) => self.push_text(&text),
            Delta::Tool {
                call_id,
                label,
                status,
            } => self.update_tool(call_id, &label, status),
        }
    }

    /// Processes a single keyboard event and returns actions for the runtime loop.
    pub(crate) fn handle_key(&mut self, key: KeyEvent) -> Vec<AppAction> {
        let mut actions: Vec<AppAction> = self.refresh_suggestions().into_iter().collect();
        actions.extend(self.route_key(key));
        self.follow_chat();
        actions.extend(self.refresh_suggestions());
        actions
    }

    fn route_key(&mut self, key: KeyEvent) -> Option<AppAction> {
        let asks = self.client.prompts.front().is_some();
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            match key.code {
                KeyCode::Char('c') => return Some(AppAction::Quit),
                KeyCode::Char('d')
                    if self.composer.is_empty() && !asks && self.picker.is_none() =>
                {
                    return Some(AppAction::Quit);
                }
                KeyCode::Char('t') => self.show_thinking = !self.show_thinking,
                KeyCode::Char('l') => self.clear_transcript(),
                KeyCode::Char('n') => self.client.change_now(),
                KeyCode::Char('a') if !asks => self.composer.move_home(),
                KeyCode::Char('e') if !asks => self.composer.move_end(),
                KeyCode::Char('w') if !asks => self.composer.delete_prev_word(),
                // Never let unhandled Ctrl+key combos type literal characters or approve prompts.
                _ => {}
            }
            return None;
        }

        let shift_tab = key.code == KeyCode::BackTab
            || (key.code == KeyCode::Tab && key.modifiers.contains(KeyModifiers::SHIFT));
        if shift_tab && self.picker.is_none() {
            self.cycle_mode();
            return None;
        }

        if asks {
            match key.code {
                KeyCode::PageUp => self.prompt_scroll = self.prompt_scroll.saturating_sub(5),
                KeyCode::PageDown => self.prompt_scroll = self.prompt_scroll.saturating_add(5),
                _ => self.handle_prompt_key(key),
            }
            return None;
        }

        match key.code {
            KeyCode::PageUp => {
                self.scroll_from_bottom = self.scroll_from_bottom.saturating_add(10);
                return None;
            }
            KeyCode::PageDown => {
                self.scroll_from_bottom = self.scroll_from_bottom.saturating_sub(10);
                return None;
            }
            _ => {}
        }

        if self.picker.is_some() {
            self.handle_picker_key(key);
            return None;
        }
        if self.usage_limit_notice.is_some() {
            return self.handle_limit_key(key);
        }
        self.handle_composer_key(key)
    }

    pub(super) fn focus_front_prompt(&mut self) {
        self.prompt_scroll = 0;
        self.prompt_shown_at = Some(Instant::now());
        self.prompt_cursor = match self.client.prompts.front() {
            // Default selection is always Deny (the row right after the provider options).
            Some(PendingPrompt::Permission(req)) => req.options.len(),
            _ => 0,
        };
    }

    pub(super) fn prompt_guard_active(&self) -> bool {
        self.prompt_shown_at
            .is_some_and(|shown| shown.elapsed() < PROMPT_GUARD_DURATION)
    }

    fn reset_transcript(&mut self) {
        self.items.clear();
        self.tool_index.clear();
        self.view.clear();
    }

    pub(super) fn clear_transcript(&mut self) {
        self.reset_transcript();
        self.scroll_from_bottom = 0;
        self.last_height = 0;
    }

    /// Stops the agent and denies what it asks.
    pub(super) fn cancel_all(&mut self) {
        self.client.cancel();
        self.notice(String::from("Cancelled."));
    }

    /// The subagents of the chat and what became of them.
    pub(super) fn agents_summary(&self) -> String {
        let chat = self.client.chat();
        let calls = chat.into_iter().flat_map(|chat| {
            let calls = chat.messages.iter().flat_map(|message| &message.tool_calls);
            calls.filter_map(|call| Some((call.status, call.subagent.as_ref()?)))
        });
        let mut summary = String::from(if chat.is_some_and(|chat| chat.delegation.enabled) {
            "Delegation is on."
        } else {
            "Delegation is off (turn it on with /delegate on)."
        });
        let mut has_any = false;
        for (status, agent) in calls {
            has_any = true;
            let state = match status {
                ToolCallStatus::Pending | ToolCallStatus::Running => "running",
                ToolCallStatus::Completed => "done",
                ToolCallStatus::Failed => "failed",
            };
            let name = agent.agent.as_deref().unwrap_or(&agent.label);
            summary.push_str("\n  ");
            summary.push_str(&sanitize_line(&format!("[{state}] {name}: {}", agent.task)));
        }
        if !has_any {
            summary.push_str("\n  No subagent was started in this chat.");
        }
        summary
    }

    /// How many subagents work.
    pub(crate) fn active_subagents(&self) -> usize {
        self.client.chat().map_or(0, |chat| chat.delegation.active)
    }

    pub(crate) fn delegates(&self) -> bool {
        let delegates = |chat: &ChatCopy| chat.delegation.enabled;
        self.client.chat().is_some_and(delegates)
    }

    pub(super) fn error(&mut self, message: &str) {
        self.items
            .push(TranscriptItem::Error(sanitize_multiline(message)));
    }

    pub(crate) fn notice(&mut self, message: String) {
        self.items.push(TranscriptItem::Notice(message));
    }

    fn push_text(&mut self, text: &str) {
        let clean = sanitize_multiline(text);
        if let Some(TranscriptItem::Assistant(buf)) = self.items.last_mut() {
            buf.push_str(&clean);
            return;
        }
        let clean = clean.trim_start_matches('\n');
        if !clean.is_empty() {
            self.items.push(TranscriptItem::Assistant(clean.to_owned()));
        }
    }

    fn push_thinking(&mut self, text: &str) {
        let clean = sanitize_multiline(text);
        if let Some(TranscriptItem::Thinking(buf)) = self.items.last_mut() {
            buf.push_str(&clean);
        } else if !clean.is_empty() {
            self.items.push(TranscriptItem::Thinking(clean));
        }
    }

    fn update_tool(&mut self, call_id: String, label: &str, status: ToolCallStatus) {
        let clean_label = sanitize_line(label);
        if let Some(&idx) = self.tool_index.get(&call_id)
            && let Some(TranscriptItem::Tool {
                label, status: old, ..
            }) = self.items.get_mut(idx)
        {
            if !clean_label.is_empty() {
                *label = clean_label;
            }
            *old = status;
            return;
        }
        if clean_label.is_empty() {
            return;
        }
        if !call_id.is_empty() {
            self.tool_index.insert(call_id.clone(), self.items.len());
        }
        self.items.push(TranscriptItem::Tool {
            call_id,
            label: clean_label,
            status,
        });
    }
}
