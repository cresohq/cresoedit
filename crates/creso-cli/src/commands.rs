//! The commands and keys of a chat. This one list feeds `/help`, `--help`, and the suggestions.

use std::fmt::Write as _;
use std::path::Path;

use creso_agents::AgentCommand;

use crate::client::GOES_ON_ALONE;

/// What a command does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CommandId {
    Mode,
    Effort,
    Model,
    Provider,
    Profile,
    New,
    Chats,
    Archive,
    Archived,
    Queue,
    Usage,
    Delegate,
    Agents,
    Cancel,
    Clear,
    Thinking,
    Help,
    Quit,
}

/// The value a command takes, which the suggestions list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ValueKind {
    None,
    Mode,
    Effort,
    Model,
    Provider,
    Profile,
    OnOff,
    Queue,
}

/// One command of `cresocli`.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Command {
    pub(crate) id: CommandId,
    /// Name without the slash.
    pub(crate) name: &'static str,
    alias: Option<&'static str>,
    /// The value as the help shows it.
    usage: &'static str,
    pub(crate) values: ValueKind,
    pub(crate) help: &'static str,
}

const fn command(
    id: CommandId,
    name: &'static str,
    (usage, values): (&'static str, ValueKind),
    help: &'static str,
) -> Command {
    Command {
        id,
        name,
        alias: None,
        usage,
        values,
        help,
    }
}

const NO_VALUE: (&str, ValueKind) = ("", ValueKind::None);

pub(crate) const COMMANDS: &[Command] = &[
    command(
        CommandId::Mode,
        "mode",
        (" [mode]", ValueKind::Mode),
        "Choose what the agent may do without asking",
    ),
    command(
        CommandId::Effort,
        "effort",
        (" [level]", ValueKind::Effort),
        "Choose how much the model thinks",
    ),
    command(
        CommandId::Model,
        "model",
        (" [id]", ValueKind::Model),
        "Switch the model of this chat",
    ),
    command(
        CommandId::Provider,
        "provider",
        (" [id]", ValueKind::Provider),
        "Switch the agent and hand the chat over",
    ),
    command(
        CommandId::Profile,
        "profile",
        (" [name]", ValueKind::Profile),
        "Switch the account and hand the chat over",
    ),
    command(CommandId::New, "new", NO_VALUE, "Start another chat"),
    command(
        CommandId::Chats,
        "chats",
        NO_VALUE,
        "Search and open the chats of the project",
    ),
    command(
        CommandId::Archive,
        "archive",
        NO_VALUE,
        "Archive this chat and start another one",
    ),
    command(
        CommandId::Archived,
        "archived",
        NO_VALUE,
        "Search the archived chats and open one again",
    ),
    command(
        CommandId::Queue,
        "queue",
        (" [send|clear]", ValueKind::Queue),
        "Show, send, or drop the waiting messages",
    ),
    command(
        CommandId::Usage,
        "usage",
        NO_VALUE,
        "Show tokens and quota windows",
    ),
    command(
        CommandId::Delegate,
        "delegate",
        (" [on|off]", ValueKind::OnOff),
        "Let the agent start subagents, or not",
    ),
    command(
        CommandId::Agents,
        "agents",
        NO_VALUE,
        "Show running and completed subagents",
    ),
    command(
        CommandId::Cancel,
        "cancel",
        NO_VALUE,
        "Stop the answer and deny open requests",
    ),
    command(
        CommandId::Clear,
        "clear",
        NO_VALUE,
        "Clear the transcript view",
    ),
    command(
        CommandId::Thinking,
        "thinking",
        NO_VALUE,
        "Show or hide the agent's thinking",
    ),
    command(
        CommandId::Help,
        "help",
        NO_VALUE,
        "Show all commands and keys",
    ),
    Command {
        alias: Some("exit"),
        ..command(CommandId::Quit, "quit", NO_VALUE, LEAVES)
    },
];

/// Windows Terminal uses Alt+Enter for its full screen.
pub(crate) const NEW_LINE_KEYS: &str = if cfg!(windows) {
    "Shift+Enter"
} else {
    "Alt+Enter, Shift+Enter"
};

const LEAVES: &str = if GOES_ON_ALONE {
    "Leave the chat; the agent goes on"
} else {
    "Leave the chat"
};

/// The keys of the terminal UI and what they do.
pub(crate) const KEYS: &[(&str, &str)] = &[
    (
        "Enter",
        "Send the message, or run the highlighted suggestion",
    ),
    (NEW_LINE_KEYS, "New line"),
    (
        "Tab",
        "Complete the suggestion, or insert the suggested next message",
    ),
    ("Shift+Tab", "Next mode: Ask, Auto, Plan"),
    (
        "Up, Down",
        "Move in the suggestions or the message, then through earlier messages",
    ),
    ("PageUp, PageDown", "Scroll the transcript"),
    ("Ctrl+T", "Show or hide the agent's thinking"),
    ("Ctrl+L", "Clear the transcript view"),
    ("Esc", "Stop the answer, or close a list"),
    ("Ctrl+C, Ctrl+D", LEAVES),
];

impl Command {
    fn is_called(&self, word: &str) -> bool {
        self.name.eq_ignore_ascii_case(word)
            || self
                .alias
                .is_some_and(|alias| alias.eq_ignore_ascii_case(word))
    }

    /// How to type the command, for example `/mode [mode]`.
    pub(crate) fn synopsis(&self) -> String {
        let alias = self.alias.map_or_default(|alias| format!(", /{alias}"));
        format!("/{}{alias}{}", self.name, self.usage)
    }
}

/// The commands and keys as an indented list, for `/help` and `--help`.
pub(crate) fn help_list(indent: &str) -> String {
    let width = 24;
    let mut out = String::from("Commands:");
    for command in COMMANDS {
        let _ = write!(
            out,
            "\n{indent}{:<width$} {}",
            command.synopsis(),
            command.help
        );
    }
    let _ = write!(
        out,
        "\n{indent}{:<width$} Suggest files of the project\n\nKeys:",
        "@"
    );
    for (key, help) in KEYS {
        let _ = write!(out, "\n{indent}{key:<width$} {help}");
    }
    out
}

/// What a submitted text means.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Input<'a> {
    /// A command of `cresocli` and the text after it.
    Command(&'static Command, &'a str),
    /// A command or skill of the agent, which gets the text as it is.
    Agent,
    /// Looks like a command, but nobody knows this word.
    Unknown(&'a str),
    /// A message for the agent.
    Message,
}

/// Decides what `text` means. `agent` are the commands the agent reported.
///
/// Only a slash at the very start makes a command, so a space in front sends any text.
pub(crate) fn classify<'a>(text: &'a str, agent: &[AgentCommand]) -> Input<'a> {
    let Some(rest) = text.strip_prefix('/') else {
        return Input::Message;
    };
    let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
    let (word, value) = rest.split_at_checked(end).unwrap_or((rest, ""));
    if let Some(command) = COMMANDS.iter().find(|command| command.is_called(word)) {
        return Input::Command(command, value.trim());
    }
    if agent.iter().any(|command| command.name == word) {
        return Input::Agent;
    }
    let is_word = word
        .chars()
        .all(|ch| ch.is_alphanumeric() || matches!(ch, '-' | '_' | ':' | '.'));
    // `/tmp is full` is a message as well: that path exists.
    if !is_word || (!word.is_empty() && Path::new("/").join(word).exists()) {
        return Input::Message;
    }
    Input::Unknown(word)
}

/// What to tell about a command `word` nobody knows, with the names that are close to it.
pub(crate) fn unknown_hint(word: &str, agent: &[AgentCommand]) -> String {
    let similar = similar_names(word, agent);
    let advice = if similar.is_empty() {
        String::from("Type / to see all commands.")
    } else {
        format!("Did you mean {}?", similar.join(", "))
    };
    format!("Unknown command /{word}. {advice} To send it as a message, put a space in front.")
}

fn similar_names(word: &str, agent: &[AgentCommand]) -> Vec<String> {
    if word.is_empty() {
        return Vec::new();
    }
    let word = word.to_ascii_lowercase();
    let own = COMMANDS.iter().map(|command| command.name);
    let agent = agent.iter().map(|command| command.name.as_str());
    let mut close: Vec<(usize, &str)> = Vec::new();
    for name in own.chain(agent) {
        let lower = name.to_ascii_lowercase();
        let distance = edit_distance(&word, &lower);
        // Short words are close to everything.
        let limit = if word.chars().count() <= 3 { 1 } else { 2 };
        let fits = distance <= limit || lower.starts_with(&word);
        if fits && !close.iter().any(|(_, known)| *known == name) {
            close.push((distance, name));
        }
    }
    close.sort_by_key(|(distance, _)| *distance);
    close
        .into_iter()
        .take(4)
        .map(|(_, name)| format!("/{}", crate::sanitize::sanitize_line(name)))
        .collect()
}

/// How many letters have to be added, removed, or replaced to turn `left` into `right`.
fn edit_distance(left: &str, right: &str) -> usize {
    let right: Vec<char> = right.chars().collect();
    let mut row: Vec<usize> = (0..=right.len()).collect();
    for (index, from) in left.chars().enumerate() {
        let mut next = Vec::with_capacity(row.len());
        next.push(index + 1);
        for (to, pair) in right.iter().zip(row.windows(2)) {
            let (diagonal, above) = match pair {
                [diagonal, above] => (*diagonal, *above),
                _ => continue,
            };
            let before = next.last().copied().unwrap_or(0);
            next.push(
                (diagonal + usize::from(from != *to))
                    .min(above + 1)
                    .min(before + 1),
            );
        }
        row = next;
    }
    row.last().copied().unwrap_or(0)
}

/// Reads `on` or `off`.
pub(crate) fn parse_switch(value: &str) -> Option<bool> {
    match value.to_ascii_lowercase().as_str() {
        "on" | "true" | "1" => Some(true),
        "off" | "false" | "0" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
