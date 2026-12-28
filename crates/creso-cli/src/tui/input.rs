//! Typing in the terminal UI: the composer's keys, the suggestions, and submitted text.

use std::path::Path;
use std::time::{Duration, Instant};

use creso_agents::{AgentCommand, ProviderId};
use creso_projects::ProjectFile;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::app::{AppAction, TranscriptItem, TuiApp};
use super::picker::{PickerKind, PickerState};
use super::suggest::{Apply, Sources, Suggestions, mention_at, suggest};
use crate::chat_settings::{ChatMode, FULL_AUTO_WARNING, STILL_CONNECTING, mode_values};
use crate::commands::{
    Command, CommandId, Input, ValueKind, classify, help_list, parse_switch, unknown_hint,
};
use crate::sanitize::sanitize_line;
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
        &self.agent_commands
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
                self.settings.models(),
                self.settings.model_id().unwrap_or_default(),
            ),
            ValueKind::Mode => {
                let active = self.settings.mode();
                let modes = self.settings.modes().into_iter();
                modes
                    .map(|mode| {
                        let current = mode == active;
                        option(mode.value(), mode.label(), mode.description(), current)
                    })
                    .collect()
            }
            ValueKind::Effort => {
                let active = self.settings.effort_value();
                let efforts = self.settings.efforts().iter();
                efforts
                    .map(|effort| {
                        let current = Some(effort.value.as_str()) == active;
                        option(&effort.value, &effort.label, "", current)
                    })
                    .collect()
            }
            ValueKind::OnOff => vec![
                option("on", "on", "", self.delegation_enabled),
                option("off", "off", "", !self.delegation_enabled),
            ],
        }
    }

    fn files(&self) -> &[ProjectFile] {
        &self.files.list
    }

    fn root(&self) -> &Path {
        Path::new(&self.meta.cwd)
    }
}

impl TuiApp {
    /// Handles a bracketed paste string into the composer.
    pub(crate) fn handle_paste(&mut self, text: &str) {
        if self.prompts.front().is_some() || self.picker.is_some() {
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
        self.items.push(TranscriptItem::Error(format!(
            "Failed to read the files of the project: {err}"
        )));
    }

    /// Brings the list up to date with the typed text. Does nothing when both are unchanged.
    pub(crate) fn refresh_suggestions(&mut self) -> Option<AppAction> {
        let covered = self.prompts.front().is_some()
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

    pub(super) fn handle_composer_key(&mut self, key: KeyEvent) -> Vec<AppAction> {
        match key.code {
            KeyCode::Esc if self.is_working() => return self.cancel_all(),
            KeyCode::Esc if !self.suggest.list.is_empty() => {
                self.suggest.closed_for = Some(self.composer.text.clone());
            }
            KeyCode::Tab => {
                let completion = self.suggest.list.completion();
                match completion.map(|suggestion| suggestion.apply.clone()) {
                    Some(Apply::Command { complete, .. }) => self.composer.set_text(complete),
                    Some(Apply::Insert { range, text }) => self.composer.replace(range, &text),
                    None => {}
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
        Vec::new()
    }

    /// Runs the highlighted suggestion, or else exactly what was typed.
    fn submit(&mut self) -> Vec<AppAction> {
        let chosen = self.suggest.list.chosen();
        match chosen.map(|suggestion| suggestion.apply.clone()) {
            Some(Apply::Insert { range, text }) => {
                self.composer.replace(range, &text);
                return Vec::new();
            }
            Some(Apply::Command { run, .. }) => self.composer.set_text(run),
            None => {}
        }
        let text = self.composer.text.clone();
        let input = classify(&text, &self.agent_commands);
        if let Input::Unknown(word) = input {
            // The text stays, so it can be corrected.
            let hint = if self.connected {
                unknown_hint(word, &self.agent_commands)
            } else {
                String::from(
                    "The agent is still connecting and has not listed its commands yet. Press Enter again in a moment.",
                )
            };
            self.notice(hint);
            return Vec::new();
        }
        self.composer.take_and_record();
        if text.trim().is_empty() {
            return Vec::new();
        }
        self.scroll_from_bottom = 0;
        match input {
            Input::Command(command, value) => self.run_command(command, value),
            // The agent only sees its command when nothing stands in front of it, so the
            // history of an earlier session waits for the next message.
            Input::Agent => self.send(&text, text.clone()),
            Input::Message | Input::Unknown(_) => {
                // Build the handoff before recording the new message so it is not sent twice.
                let wire = self.history.prepare_wire_prompt(&text);
                self.send(&text, wire)
            }
        }
    }

    fn send(&mut self, text: &str, wire: String) -> Vec<AppAction> {
        self.items.push(TranscriptItem::User(text.to_owned()));
        self.history.record_user(text);
        self.start_turn();
        // Once one message waits for the connection, the ones behind it do as well.
        if self.settings.holds_messages() || !self.held.is_empty() {
            self.held.push(wire);
            return Vec::new();
        }
        vec![AppAction::SendPrompt(wire)]
    }

    fn run_command(&mut self, command: &'static Command, value: &str) -> Vec<AppAction> {
        if command.values == ValueKind::None && !value.is_empty() {
            self.notice(format!("/{} takes no value.", command.name));
            return Vec::new();
        }
        match command.id {
            CommandId::Provider if value.is_empty() => {
                return vec![AppAction::OpenPicker(PickerKind::Provider)];
            }
            CommandId::Provider => {
                if let Some(provider) = ProviderId::parse(value) {
                    return vec![AppAction::SwitchProvider(provider)];
                }
                let known = self.choices.providers.iter();
                let known: Vec<&str> = known.map(|option| option.value.as_str()).collect();
                self.notice(format!(
                    "Unknown provider '{value}'. Available: {}.",
                    known.join(", ")
                ));
            }
            CommandId::Profile if value.is_empty() => {
                return vec![AppAction::OpenPicker(PickerKind::Profile)];
            }
            CommandId::Profile => return vec![AppAction::SwitchProfile(value.to_owned())],
            CommandId::Model if value.is_empty() => {
                return vec![AppAction::OpenPicker(PickerKind::Model)];
            }
            CommandId::Model => return self.choose_model(value),
            CommandId::Mode if value.is_empty() => {
                return vec![AppAction::OpenPicker(PickerKind::Mode)];
            }
            CommandId::Mode => {
                if let Some(mode) = ChatMode::parse(value) {
                    return self.choose_mode(mode);
                }
                self.notice(format!(
                    "Unknown mode '{value}'. Available: {}.",
                    mode_values(&self.settings.modes())
                ));
            }
            CommandId::Effort if value.is_empty() => {
                return vec![AppAction::OpenPicker(PickerKind::Effort)];
            }
            CommandId::Effort => return self.choose_effort(value),
            CommandId::Delegate => {
                let wanted = if value.is_empty() {
                    Some(!self.delegation_enabled)
                } else {
                    parse_switch(value)
                };
                if let Some(enabled) = wanted {
                    return vec![AppAction::SetDelegation(enabled)];
                }
                self.notice(String::from("Usage: /delegate [on|off]"));
            }
            CommandId::Agents => return vec![AppAction::ShowAgents],
            CommandId::Quit => return vec![AppAction::Quit],
            CommandId::Cancel => return self.cancel_all(),
            CommandId::Usage => {
                let summary = self.usage.as_ref().map_or_else(
                    || String::from("Usage: refreshing quota telemetry…"),
                    format_usage_summary,
                );
                self.notice(summary);
                return vec![AppAction::RefreshUsage];
            }
            CommandId::Clear => {
                self.clear_transcript();
                self.history.clear();
            }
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
        Vec::new()
    }

    /// Opens the list for `/provider`, `/profile`, `/model`, `/mode`, or `/effort`.
    pub(crate) fn open_picker(&mut self, kind: PickerKind) {
        let items = self.values(kind.values());
        if !items.is_empty() {
            self.picker = Some(PickerState::new(kind, items));
            return;
        }
        self.notice(if !self.connected {
            String::from(STILL_CONNECTING)
        } else if kind == PickerKind::Effort {
            self.settings.no_efforts()
        } else {
            String::from("There is nothing to choose from.")
        });
    }

    pub(super) fn choose_model(&mut self, wanted: &str) -> Vec<AppAction> {
        match self.settings.set_model(wanted) {
            Ok(change) => {
                self.notice(format!("Model: {}.", self.settings.model_or_agent()));
                vec![AppAction::ChangeSettings(vec![change])]
            }
            Err(message) => self.refuse(message),
        }
    }

    pub(super) fn choose_effort(&mut self, wanted: &str) -> Vec<AppAction> {
        match self.settings.set_effort(wanted) {
            Ok(Some(change)) => {
                let effort = self.settings.effort_value().unwrap_or_default();
                let notice = format!("Effort: {}.", sanitize_line(effort));
                self.notice(notice);
                vec![AppAction::ChangeSettings(vec![change])]
            }
            Ok(None) => {
                self.notice(String::from(
                    "The effort is set once the agent is connected.",
                ));
                Vec::new()
            }
            Err(message) => self.refuse(message),
        }
    }

    /// Switches the mode and tells what it means.
    pub(super) fn choose_mode(&mut self, mode: ChatMode) -> Vec<AppAction> {
        let actions = match self.set_mode(mode) {
            Ok(actions) => actions,
            Err(message) => return self.refuse(message),
        };
        self.notice(if mode == ChatMode::FullAuto {
            String::from(FULL_AUTO_WARNING)
        } else {
            format!("Mode: {}. The agent {}.", mode.label(), mode.description())
        });
        actions
    }

    /// Shift+Tab: goes on to the next mode. With an open request, the change waits for its
    /// answer, so it never decides anything the user was asked about.
    pub(super) fn cycle_mode(&mut self) -> Vec<AppAction> {
        let current = self
            .deferred_mode
            .or_else(|| self.settings.pending_mode())
            .unwrap_or_else(|| self.settings.mode());
        let next = self.settings.mode_after(current);
        if self.prompts.front().is_some() {
            self.deferred_mode = Some(next);
            return Vec::new();
        }
        self.set_mode(next)
            .unwrap_or_else(|message| self.refuse(message))
    }

    /// Applies the mode chosen while a request was open, once all of them are answered.
    pub(crate) fn apply_deferred_mode(&mut self) -> Vec<AppAction> {
        if self.prompts.front().is_some() {
            return Vec::new();
        }
        let Some(mode) = self.deferred_mode.take() else {
            return Vec::new();
        };
        self.set_mode(mode)
            .unwrap_or_else(|message| self.refuse(message))
    }

    fn set_mode(&mut self, mode: ChatMode) -> Result<Vec<AppAction>, String> {
        let changes = self.settings.set_mode(mode)?;
        self.suggest.outdated();
        Ok(vec![AppAction::ChangeSettings(changes)])
    }

    fn refuse(&mut self, message: String) -> Vec<AppAction> {
        self.items.push(TranscriptItem::Error(message));
        Vec::new()
    }

    pub(crate) fn notice(&mut self, message: String) {
        self.items.push(TranscriptItem::Notice(message));
    }
}
