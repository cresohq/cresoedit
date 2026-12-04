//! Slash commands advertised by agent CLIs.

/// A slash command an agent CLI accepts at the start of a prompt (e.g. `/review`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentCommand {
    /// Command name without the leading slash.
    pub name: String,
    /// Short human-readable description.
    pub description: String,
    /// Placeholder describing the expected arguments, if the command takes any.
    pub input_hint: Option<String>,
}

impl AgentCommand {
    /// Returns whether `name` can be sent as `/name` at the start of a prompt.
    pub fn is_valid_name(name: &str) -> bool {
        !name.is_empty() && !name.starts_with('/') && !name.chars().any(char::is_whitespace)
    }

    /// Text that invokes this command, followed by a space when it expects arguments.
    pub fn invocation(&self) -> String {
        if self.input_hint.is_some() {
            format!("/{} ", self.name)
        } else {
            format!("/{}", self.name)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::AgentCommand;

    fn command(name: &str, input_hint: Option<&str>) -> AgentCommand {
        AgentCommand {
            name: name.to_owned(),
            description: String::new(),
            input_hint: input_hint.map(ToOwned::to_owned),
        }
    }

    #[test]
    fn invocation_leaves_room_for_arguments_only_when_expected() {
        assert_eq!(command("compact", None).invocation(), "/compact");
        assert_eq!(command("review", Some("PR")).invocation(), "/review ");
    }

    #[test]
    fn names_must_be_a_single_word_without_slash() {
        for name in ["review", "plugin:skill", "mcp__github__list"] {
            assert!(AgentCommand::is_valid_name(name), "{name}");
        }
        for name in ["", "/review", "two words", "tab\tname"] {
            assert!(!AgentCommand::is_valid_name(name), "{name:?}");
        }
    }
}
