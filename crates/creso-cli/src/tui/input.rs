//! Typing in the terminal UI: the composer's keys, the suggestions, and submitted text.

use std::path::Path;
use std::time::{Duration, Instant};

use creso_agents::{AgentCommand, ProviderId};
use creso_projects::ProjectFile;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::app::{AppAction, TuiApp};
use super::picker::{PickerKind, PickerState};
use super::suggest::{Apply, Sources, Suggestions, mention_at, suggest};
use crate::chat_settings::{ChatMode, FULL_AUTO_WARNING, STILL_CONNECTING, mode_values};
use crate::client::{ChatList, Switch};
use crate::commands::{
    Command, CommandId, Input, ValueKind, classify, help_list, parse_switch, unknown_hint,
};
use crate::providers::resolve_profile;
use crate::sanitize::{sanitize_line, sanitize_multiline};
use crate::switching::{PickerOption, available_model_entries, format_usage_summary};

/// After this time, a new `@` reads the files again, because the agent may have added some.
const FILES_FRESH: Duration = Duration::from_secs(5);

/// The files suggested after `@`.
#[derive(Debug, Default)]
pub(crate) struct ProjectFiles {
    list: Vec<ProjectFile>,
    loading: bool,
    read_at: Option<Instant>,
}

/// State of the suggestions between two keys.
#[derive(Debug, Default)]
pub(crate) struct SuggestState {
    pub(crate) list: Suggestions,
    /// Text and cursor the list was made for.
    made_for: Option<(String, usize)>,
    /// The text the user closed the list for.
    closed_for: Option<String>,
}

impl SuggestState {
    /// The commands, values, or files changed.
    pub(super) fn outdated(&mut self) {
        self.made_for = None;
    }

    /// There is no room to show the list: until the text changes, no key can choose from it.
    pub(super) fn hide(&mut self) {
        self.list = Suggestions::default();
    }
}

/// Providers and accounts to choose from, which only change with a switch.
#[derive(Debug, Default)]
pub(crate) struct Choices {
    pub(crate) providers: Vec<PickerOption>,
    pub(crate) profiles: Vec<PickerOption>,
}

impl Sources for TuiApp {
    fn agent_commands(&self) -> &[AgentCommand] {
        self.commands_of_agent()
    }

    fn values(&self, kind: ValueKind) -> Vec<PickerOption> {
        let option = |value: &str, label: &str, detail: &str, current: bool| PickerOption {
            value: value.to_owned(),
            label: label.to_owned(),
            detail: match (detail, current) {
                (detail, false) => detail.to_owned(),
                ("", true) => String::from("current"),
                (detail, true) => format!("{detail} · current"),
            },
        };
        match kind {
            ValueKind::None => Vec::new(),
            ValueKind::Provider => self.choices.providers.clone(),
            ValueKind::Profile => self.choices.profiles.clone(),
            ValueKind::Model => available_model_entries(
                self.client.settings.models(),
                self.client.settings.model_id().unwrap_or_default(),
            ),
            ValueKind::Mode => {
                let active = self.client.settings.mode();
                let modes = self.client.settings.modes().into_iter();
                modes
                    .map(|mode| {
                        let current = mode == active;
                        option(mode.value(), mode.label(), mode.description(), current)
                    })
                    .collect()
            }
            ValueKind::Effort => {
                let active = self.client.settings.effort_value();
                let efforts = self.client.settings.efforts().iter();
                efforts
                    .map(|effort| {
                        let current = Some(effort.value.as_str()) == active;
                        option(&effort.value, &effort.label, "", current)
                    })
                    .collect()
            }
            ValueKind::OnOff => vec![
                option("on", "on", "", self.delegates()),
                option("off", "off", "", !self.delegates()),
            ],
            ValueKind::Queue => vec![
                option("send", "send", "send the waiting messages", false),
                option("clear", "clear", "drop the waiting messages", false),
            ],
        }
    }

    fn files(&self) -> &[ProjectFile] {
        &self.files.list
    }

    fn root(&self) -> &Path {
        self.folder()
    }
}

impl TuiApp {
    /// Handles a bracketed paste string into the composer.
    pub(crate) fn handle_paste(&mut self, text: &str) {
        if self.client.prompts.front().is_some() || self.picker.is_some() {
            return;
        }
        self.composer.insert_paste(text);
    }

    /// Takes over the files that were read for the suggestions.
    pub(crate) fn set_files(&mut self, files: Vec<ProjectFile>) {
        self.files = ProjectFiles {
            list: files,
            loading: false,
            read_at: Some(Instant::now()),
        };
        self.suggest.outdated();
    }

    pub(super) fn files_failed(&mut self, err: &std::io::Error) {
        self.set_files(Vec::new());
        self.error(&format!("Failed to read the files of the project: {err}"));
    }

    /// Brings the list up to date with the typed text. Does nothing when both are unchanged.
    pub(crate) fn refresh_suggestions(&mut self) -> Option<AppAction> {
        let covered = self.client.prompts.front().is_some()
            || self.picker.is_some()
            || self.usage_limit_notice.is_some();
        let (text, cursor) = (self.composer.text.as_str(), self.composer.cursor);
        if covered || self.suggest.closed_for.as_deref() == Some(text) {
            self.suggest.list = Suggestions::default();
            self.suggest.made_for = None;
            return None;
        }
        self.suggest.closed_for = None;
        let known = self.suggest.made_for.as_ref();
        if known.is_some_and(|(known, at)| known == text && *at == cursor) {
            return None;
        }
        let same_text = known.is_none();
        let mentions = mention_at(text, cursor).is_some();
        let mentioned = known.is_some_and(|(text, at)| mention_at(text, *at).is_some());
        let mut list = suggest(text, cursor, self);
        if same_text && let Some(chosen) = self.suggest.list.chosen() {
            // New commands or files do not take away what the user highlighted.
            list.selected = list.items.iter().position(|item| item == chosen);
        }
        self.suggest.made_for = Some((text.to_owned(), cursor));
        self.suggest.list = list;
        let old = self
            .files
            .read_at
            .is_none_or(|read| read.elapsed() > FILES_FRESH);
        if mentions && !mentioned && old && !self.files.loading {
            self.files.loading = true;
            return Some(AppAction::ReadFiles);
        }
        None
    }

    /// The next message the agent suggests, while the input is empty and nothing waits.
    pub(super) fn suggested_message(&self) -> Option<&str> {
        if !self.composer.is_empty() {
            return None;
        }
        let text = self.client.chat()?.suggested_message()?;
        // Also what the manager has not heard yet.
        self.client.waiting().texts.is_empty().then_some(text)
    }

    pub(super) fn handle_composer_key(&mut self, key: KeyEvent) -> Option<AppAction> {
        match key.code {
            KeyCode::Esc if self.is_working() => self.cancel_all(),
            KeyCode::Esc if !self.suggest.list.is_empty() => {
                self.suggest.closed_for = Some(self.composer.text.clone());
            }
            KeyCode::Tab => {
                let completion = self.suggest.list.completion();
                match completion.map(|suggestion| suggestion.apply.clone()) {
                    Some(Apply::Command { complete, .. }) => self.composer.set_text(complete),
                    Some(Apply::Insert { range, text }) => self.composer.replace(range, &text),
                    None => {
                        if let Some(text) = self.suggested_message().map(sanitize_multiline) {
                            self.composer.set_text(text);
                        }
                    }
                }
            }
            KeyCode::Up => {
                if self.suggest.list.selected.is_some() {
                    self.suggest.list.move_up();
                } else if !self.composer.move_up() {
                    self.composer.history_prev();
                }
            }
            KeyCode::Down => {
                let list = &mut self.suggest.list;
                // An earlier message that is a command opens the list as well.
                let browsing = self.composer.is_browsing() && list.selected.is_none();
                if !list.is_empty() && !browsing {
                    list.move_down();
                } else if !self.composer.move_down() {
                    self.composer.history_next();
                }
            }
            KeyCode::Left => self.composer.move_left(),
            KeyCode::Right => self.composer.move_right(),
            KeyCode::Home => self.composer.move_home(),
            KeyCode::End => self.composer.move_end(),
            KeyCode::Backspace => self.composer.backspace(),
            KeyCode::Delete => self.composer.delete(),
            KeyCode::Enter
                if key
                    .modifiers
                    .intersects(KeyModifiers::SHIFT | KeyModifiers::ALT) =>
            {
                self.composer.insert_char('\n');
            }
            KeyCode::Enter => return self.submit(),
            KeyCode::Char(ch)
                if !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                self.composer.insert_char(ch);
            }
            _ => {}
        }
        None
    }

    /// Runs the highlighted suggestion, or else exactly what was typed.
    fn submit(&mut self) -> Option<AppAction> {
        let chosen = self.suggest.list.chosen();
        match chosen.map(|suggestion| suggestion.apply.clone()) {
            Some(Apply::Insert { range, text }) => {
                self.composer.replace(range, &text);
                return None;
            }
            Some(Apply::Command { run, .. }) => self.composer.set_text(run),
            None => {}
        }
        let text = self.composer.text.clone();
        let input = classify(&text, self.commands_of_agent());
        if let Input::Unknown(word) = input {
            // The text stays, so it can be corrected.
            let hint = if self.client.settings.is_connected() {
                unknown_hint(word, self.commands_of_agent())
            } else {
                self.client.wake();
                String::from(
                    "The agent is still connecting and has not listed its commands yet. Press Enter again in a moment.",
                )
            };
            self.notice(hint);
            return None;
        }
        self.composer.take_and_record();
        if text.trim().is_empty() {
            return None;
        }
        self.scroll_from_bottom = 0;
        match input {
            Input::Command(command, value) => self.run_command(command, value),
            Input::Agent | Input::Message | Input::Unknown(_) => {
                self.client.send(text);
                None
            }
        }
    }

    fn run_command(&mut self, command: &'static Command, value: &str) -> Option<AppAction> {
        if command.values == ValueKind::None && !value.is_empty() {
            self.notice(format!("/{} takes no value.", command.name));
            return None;
        }
        let lists = match command.id {
            CommandId::Provider => Some(PickerKind::Provider),
            CommandId::Profile => Some(PickerKind::Profile),
            CommandId::Model => Some(PickerKind::Model),
            CommandId::Mode => Some(PickerKind::Mode),
            CommandId::Effort => Some(PickerKind::Effort),
            _ => None,
        };
        if let Some(kind) = lists.filter(|_| value.is_empty()) {
            return Some(AppAction::OpenPicker(kind));
        }
        match command.id {
            CommandId::Provider => self.choose_provider(value),
            CommandId::Profile => self.choose_profile(value),
            CommandId::Model => self.choose_model(value),
            CommandId::Mode => {
                if let Some(mode) = ChatMode::parse(value) {
                    self.choose_mode(mode);
                } else {
                    self.notice(format!(
                        "Unknown mode '{value}'. Available: {}.",
                        mode_values(&self.client.settings.modes())
                    ));
                }
            }
            CommandId::Effort => self.choose_effort(value),
            CommandId::New => self.client.new_chat(),
            CommandId::Chats => self.client.list_chats(ChatList::Open),
            CommandId::Archive => self.client.archive_chat(),
            CommandId::Archived => self.client.list_chats(ChatList::Archived),
            CommandId::Queue => self.run_queue(value),
            CommandId::Delegate => {
                let wanted = if value.is_empty() {
                    Some(!self.delegates())
                } else {
                    parse_switch(value)
                };
                if let Some(enabled) = wanted {
                    self.client.delegate(enabled);
                    let state = if enabled { "on" } else { "off" };
                    self.notice(format!("Delegation {state}."));
                } else {
                    self.notice(String::from("Usage: /delegate [on|off]"));
                }
            }
            CommandId::Agents => self.notice(self.agents_summary()),
            CommandId::Quit => return Some(AppAction::Quit),
            CommandId::Cancel => self.cancel_all(),
            CommandId::Usage => {
                let usage = self.client.chat().map(|chat| &chat.usage);
                let summary = usage.map_or_else(
                    || String::from("Usage: refreshing quota telemetry…"),
                    format_usage_summary,
                );
                self.notice(summary);
                self.client.read_usage();
            }
            CommandId::Clear => self.clear_transcript(),
            CommandId::Thinking => {
                self.show_thinking = !self.show_thinking;
                let state = if self.show_thinking {
                    "shown"
                } else {
                    "hidden"
                };
                self.notice(format!("Thinking blocks {state}."));
            }
            CommandId::Help => self.notice(help_list("  ")),
        }
        None
    }

    /// Opens the list for `/provider`, `/profile`, `/model`, `/mode`, or `/effort`.
    pub(crate) fn open_picker(&mut self, kind: PickerKind) {
        let items = self.values(kind.values());
        if !items.is_empty() {
            self.picker = Some(PickerState::new(kind, items));
            return;
        }
        let why = if !self.client.settings.is_connected() {
            self.client.wake();
            String::from(STILL_CONNECTING)
        } else if kind == PickerKind::Effort {
            self.client.settings.no_efforts()
        } else {
            String::from("There is nothing to choose from.")
        };
        self.notice(why);
    }

    fn choose_provider(&mut self, value: &str) {
        if let Some(provider) = ProviderId::parse(value) {
            self.client.switch(Switch::Provider(provider));
            return;
        }
        let known = self.choices.providers.iter();
        let known: Vec<&str> = known.map(|option| option.value.as_str()).collect();
        self.notice(format!(
            "Unknown provider '{value}'. Available: {}.",
            known.join(", ")
        ));
    }

    fn choose_profile(&mut self, value: &str) {
        let provider = self.client.settings.provider();
        match resolve_profile(&self.client.profiles, provider, Some(value)) {
            Ok(Some(profile)) => self.client.switch(Switch::Account(profile.id)),
            Ok(None) => {}
            Err(message) => self.error(&message),
        }
    }

    fn run_queue(&mut self, value: &str) {
        let waiting = self.client.waiting();
        if waiting.texts.is_empty() && !waiting.is_paused {
            self.notice(String::from("No message waits."));
            return;
        }
        match value.to_ascii_lowercase().as_str() {
            "send" => self.client.settle_queue(true),
            "clear" => self.client.settle_queue(false),
            "" => {
                let mut list = String::from(if waiting.is_paused {
                    "These messages wait because an earlier start may have sent them. `/queue send` sends them, `/queue clear` drops them."
                } else {
                    "These messages are sent after the running answer. `/queue clear` drops them."
                });
                for text in &waiting.texts {
                    list.push_str("\n  ");
                    list.push_str(&sanitize_line(text));
                }
                self.notice(list);
            }
            _ => self.notice(String::from("Usage: /queue [send|clear]")),
        }
    }

    pub(super) fn choose_model(&mut self, wanted: &str) {
        match self.client.settings.set_model(wanted) {
            Ok(change) => {
                self.notice(if change.is_some() {
                    format!("Model: {}.", self.client.settings.model_or_agent())
                } else {
                    String::from("The model is set once the agent is connected.")
                });
                self.client.change(change.into_iter().collect());
            }
            Err(message) => self.error(&message),
        }
    }

    pub(super) fn choose_effort(&mut self, wanted: &str) {
        match self.client.settings.set_effort(wanted) {
            Ok(change) => {
                let effort = self.client.settings.effort_value();
                let effort = effort.filter(|_| change.is_some()).map(sanitize_line);
                self.notice(effort.map_or_else(
                    || String::from("The effort is set once the agent is connected."),
                    |effort| format!("Effort: {effort}."),
                ));
                self.client.change(change.into_iter().collect());
            }
            Err(message) => self.error(&message),
        }
    }

    /// Switches the mode and tells what it means.
    pub(super) fn choose_mode(&mut self, mode: ChatMode) {
        if self.set_mode(mode) {
            self.notice(if mode == ChatMode::FullAuto {
                String::from(FULL_AUTO_WARNING)
            } else {
                format!("Mode: {}. The agent {}.", mode.label(), mode.description())
            });
        }
    }

    /// Shift+Tab: goes on to the next mode. With an open request, the change waits for its
    /// answer, so it never decides anything the user was asked about.
    pub(super) fn cycle_mode(&mut self) {
        let settings = &self.client.settings;
        let current = self
            .deferred_mode
            .or_else(|| settings.pending_mode())
            .unwrap_or_else(|| settings.mode());
        let next = settings.mode_after(current);
        if self.client.prompts.front().is_some() {
            self.deferred_mode = Some(next);
        } else {
            self.set_mode(next);
        }
    }

    /// Applies the mode chosen while a request was open, once all of them are answered.
    pub(super) fn apply_deferred_mode(&mut self) {
        if self.client.prompts.front().is_none()
            && let Some(mode) = self.deferred_mode.take()
        {
            self.set_mode(mode);
        }
    }

    /// Returns whether the chat has this mode.
    fn set_mode(&mut self, mode: ChatMode) -> bool {
        match self.client.settings.set_mode(mode) {
            Ok(changes) => {
                self.client.change(changes);
                self.suggest.outdated();
                true
            }
            Err(message) => {
                self.error(&message);
                false
            }
        }
    }
}
