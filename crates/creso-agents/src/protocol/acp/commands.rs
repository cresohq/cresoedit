//! ACP `available_commands_update` parsing.

use std::collections::HashSet;

use serde_json::Value;

use crate::AgentCommand;

/// Reads the complete command list from an `available_commands_update` session update.
///
/// Invalid or duplicate names are skipped; the provider's order is kept.
pub(super) fn parse_available_commands(update: &Value) -> Vec<AgentCommand> {
    let Some(items) = update
        .get("availableCommands")
        .or_else(|| update.get("available_commands"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    items
        .iter()
        .filter_map(parse_command)
        .filter(|command| seen.insert(command.name.clone()))
        .collect()
}

fn parse_command(item: &Value) -> Option<AgentCommand> {
    let raw = item.get("name")?.as_str()?.trim();
    let name = raw.strip_prefix('/').unwrap_or(raw);
    if !AgentCommand::is_valid_name(name) {
        return None;
    }
    let text = |value: Option<&Value>| {
        value
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(ToOwned::to_owned)
    };
    Some(AgentCommand {
        name: name.to_owned(),
        description: text(item.get("description")).unwrap_or_default(),
        input_hint: text(item.get("input").and_then(|input| input.get("hint"))),
    })
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::parse_available_commands;
    use crate::AgentCommand;

    #[test]
    fn parses_documented_frame() -> Result<(), Box<dyn std::error::Error>> {
        // https://agentclientprotocol.com/protocol/slash-commands
        let frame: Value = serde_json::from_str(include_str!(
            "../fixtures/acp/available-commands-update.json"
        ))?;
        let update = frame.pointer("/params/update").ok_or("missing update")?;
        assert_eq!(
            parse_available_commands(update),
            [
                AgentCommand {
                    name: String::from("web"),
                    description: String::from("Search the web for information"),
                    input_hint: Some(String::from("query to search for")),
                },
                AgentCommand {
                    name: String::from("test"),
                    description: String::from("Run tests for the current project"),
                    input_hint: None,
                },
            ]
        );
        Ok(())
    }

    #[test]
    fn skips_invalid_and_duplicate_names_and_strips_slashes() {
        let update = json!({
            "available_commands": [
                { "name": "/compact", "description": "  " },
                { "name": "compact", "description": "duplicate" },
                { "name": "two words" },
                { "name": "" },
                { "description": "nameless" },
                { "name": "plugin:skill", "input": { "hint": " " } },
            ]
        });
        let names: Vec<_> = parse_available_commands(&update)
            .into_iter()
            .map(|command| (command.name, command.description, command.input_hint))
            .collect();
        assert_eq!(
            names,
            [
                (String::from("compact"), String::new(), None),
                (String::from("plugin:skill"), String::new(), None),
            ]
        );
    }

    #[test]
    fn missing_list_clears_commands() {
        assert_eq!(parse_available_commands(&json!({})), []);
    }
}
