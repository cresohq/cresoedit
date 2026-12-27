//! Filtering and ordering for the composer's `/` menu: the agent's slash commands and the
//! app-wide saved skills.

#[cfg(test)]
mod tests;

use std::ops::Range;

use creso_agents::AgentCommand;
use creso_core::prompt_skills::PromptSkills;

/// A `/word` being typed at the caret, alone on its line.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct MenuQuery {
    /// UTF-8 byte range of `/word` in the draft.
    pub(super) range: Range<usize>,
    /// Lowercased text after the slash.
    pub(super) prefix: String,
    /// Only whitespace precedes the query, so the agent will read it as a command.
    at_prompt_start: bool,
}

/// One selectable row of the menu.
#[derive(Debug, Clone, Copy)]
pub(super) enum MenuChoice<'a> {
    Agent(&'a AgentCommand),
    Skill(&'a str),
    Create,
}

/// A menu row detached from the borrowed command and skill lists.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum PickedChoice {
    Agent {
        /// Text replacing the query: `/name` and a space for the arguments.
        invocation: String,
        /// The command expects arguments, so it is never sent right away.
        takes_input: bool,
    },
    Skill(String),
    Create,
}

/// Whether picking an agent command sends it at once. Enter only inserts it, so the user can
/// describe the request after it; Shift+Enter runs a command that takes no arguments.
pub(super) const fn runs_command_now(takes_input: bool, shift: bool) -> bool {
    shift && !takes_input
}

impl MenuChoice<'_> {
    pub(super) fn pick(self) -> PickedChoice {
        match self {
            Self::Agent(command) => PickedChoice::Agent {
                invocation: command.invocation(),
                takes_input: command.input_hint.is_some(),
            },
            Self::Skill(name) => PickedChoice::Skill(name.to_owned()),
            Self::Create => PickedChoice::Create,
        }
    }
}

/// Display text for one menu row.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct MenuRow<'a> {
    pub(super) command: String,
    pub(super) hint: Option<String>,
    pub(super) description: Option<&'a str>,
    /// Where the entry comes from (the agent's display name or `Skill`).
    pub(super) source: &'static str,
}

impl<'a> MenuChoice<'a> {
    pub(super) fn row(self, skills: &'a PromptSkills, agent_label: &'static str) -> MenuRow<'a> {
        match self {
            Self::Agent(command) => MenuRow {
                command: format!("/{}", command.name),
                hint: command.input_hint.as_ref().map(|hint| format!("<{hint}>")),
                description: Some(command.description.as_str()).filter(|text| !text.is_empty()),
                source: agent_label,
            },
            Self::Skill(name) => MenuRow {
                command: format!("/{name}"),
                hint: None,
                description: skills
                    .get(name)
                    .and_then(|text| text.lines().map(str::trim).find(|line| !line.is_empty())),
                source: tr!("agents.command_menu.skill"),
            },
            Self::Create => MenuRow {
                command: String::from("/create"),
                hint: None,
                description: Some(tr!("agents.command_menu.create_skill")),
                source: tr!("agents.command_menu.skill"),
            },
        }
    }

    /// Keyboard hints for the selected row.
    pub(super) fn shortcuts(self) -> Vec<&'static str> {
        match self {
            Self::Agent(command) if command.input_hint.is_some() => {
                vec![tr!("agents.command_menu.enter_insert_command")]
            }
            Self::Agent(_) => vec![
                tr!("agents.command_menu.enter_insert_command"),
                tr!("agents.command_menu.shift_enter_run_command"),
            ],
            Self::Skill(_) => vec![
                tr!("agents.command_menu.enter_attach_skill"),
                tr!("agents.command_menu.shift_enter_insert_text"),
            ],
            Self::Create => Vec::new(),
        }
    }
}

const fn is_query_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b':' | b'.')
}

fn starts_with_ignore_case(name: &str, prefix: &str) -> bool {
    name.get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
}

impl MenuQuery {
    /// Finds a `/word` that ends at a collapsed caret and is the only text on its line.
    pub(super) fn at(draft: &str, selection: Range<usize>) -> Option<Self> {
        if !selection.is_empty() {
            return None;
        }
        let before = draft.get(..selection.start)?;
        let after = draft.get(selection.end..)?;
        let line = before.rsplit('\n').next()?.trim_start();
        let prefix = line.strip_prefix('/')?;
        if !after.split('\n').next()?.trim().is_empty() || !prefix.bytes().all(is_query_byte) {
            return None;
        }
        let start = before.len() - line.len();
        Some(Self {
            range: start..before.len(),
            prefix: prefix.to_ascii_lowercase(),
            at_prompt_start: before.get(..start)?.trim().is_empty(),
        })
    }

    /// Agent commands first (prefix matches, then other matches), then saved skills, then
    /// `/create`. Agent commands are only offered at the start of the prompt.
    pub(super) fn matches<'a>(
        &self,
        commands: &'a [AgentCommand],
        skills: &'a PromptSkills,
    ) -> Vec<MenuChoice<'a>> {
        let mut choices = Vec::new();
        if self.at_prompt_start {
            let (prefixed, others): (Vec<_>, Vec<_>) = commands
                .iter()
                .filter(|command| {
                    starts_with_ignore_case(&command.name, &self.prefix)
                        || command.name.to_ascii_lowercase().contains(&self.prefix)
                })
                .partition(|command| starts_with_ignore_case(&command.name, &self.prefix));
            choices.extend(prefixed.into_iter().map(MenuChoice::Agent));
            choices.extend(others.into_iter().map(MenuChoice::Agent));
        }
        choices.extend(
            skills
                .iter()
                .filter(|(name, _)| name.starts_with(&self.prefix))
                .map(|(name, _)| MenuChoice::Skill(name)),
        );
        if "create".starts_with(&self.prefix) {
            choices.push(MenuChoice::Create);
        }
        choices
    }
}
