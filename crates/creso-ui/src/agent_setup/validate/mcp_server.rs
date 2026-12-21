//! Checks a proposed MCP server: a new key (not a user server, an extension server, or
//! `cresoedit`), and the same rules as Settings → MCP Servers → Add server.

use std::fmt::Write as _;

use creso_agents::creso_mcp::setup::{McpEnvRequest, McpServerScope};
use creso_core::user_mcp::{RESERVED_KEYS, UserMcpEnv, UserMcpServer, validate_save};

use super::super::context::SetupContext;
use super::super::plan::{ConfigEdit, Edit, PlannedChange};

/// Warning under every MCP server row.
pub(crate) const NOTE: &str = "The server runs as a program with your user permissions in new chats. Check the command before you apply it.";

/// The fields of an `mcp_server` change.
pub(crate) struct McpServerRequest<'a> {
    pub(crate) key: &'a str,
    pub(crate) command: &'a str,
    pub(crate) args: &'a [String],
    pub(crate) env: &'a [McpEnvRequest],
    pub(crate) scope: McpServerScope,
}

/// The dialog row of a new MCP server, or why it cannot be added.
pub(crate) fn mcp_server(
    request: &McpServerRequest<'_>,
    ctx: &SetupContext,
) -> Result<PlannedChange, String> {
    let key = request.key;
    if RESERVED_KEYS.contains(&key) {
        return Err(format!(
            "`{key}` is CresoEdit's own MCP server and cannot be proposed."
        ));
    }
    if ctx.config.user_mcp_servers.iter().any(|s| s.key == key) {
        return Err(format!(
            "An MCP server named `{key}` already exists. Agents can only add new servers: pick another key."
        ));
    }
    if ctx.extension_mcp_keys.iter().any(|known| known == key) {
        return Err(format!(
            "`{key}` is the name of an extension's MCP server. Agents can only add new servers: pick another key."
        ));
    }
    let project = match request.scope {
        McpServerScope::Global => None,
        McpServerScope::Project => Some(ctx.project_root.to_string_lossy().into_owned()),
    };
    let server = UserMcpServer {
        key: key.to_owned(),
        command: request.command.to_owned(),
        args: request.args.to_vec(),
        env: request
            .env
            .iter()
            .map(|variable| match variable {
                McpEnvRequest::Plain { name, value } => UserMcpEnv {
                    name: name.clone(),
                    value: value.clone(),
                    secret: false,
                },
                McpEnvRequest::Secret { name } => UserMcpEnv {
                    name: name.clone(),
                    value: String::new(),
                    secret: true,
                },
            })
            .collect(),
        enabled: true,
        project,
    };
    validate_save(&ctx.config.user_mcp_servers, None, &server).map_err(|err| err.to_string())?;
    Ok(PlannedChange {
        area: "MCP server",
        title: key.to_owned(),
        old: None,
        new: describe(&server),
        note: Some(String::from(NOTE)),
        edit: Edit::Config(ConfigEdit::McpServer(server)),
    })
}

/// The row's text: scope, the full command line, every variable, and the secrets by name.
pub(crate) fn describe(server: &UserMcpServer) -> String {
    let scope = server.project.as_deref().map_or_else(
        || String::from("All projects"),
        |folder| format!("Only this project ({folder})"),
    );
    let command = std::iter::once(server.command.as_str())
        .chain(server.args.iter().map(String::as_str))
        .map(shell_word)
        .collect::<Vec<_>>()
        .join(" ");
    let mut lines = vec![format!("Scope: {scope}"), format!("Command: {command}")];
    for variable in server.env.iter().filter(|variable| !variable.secret) {
        lines.push(format!("Variable: {}={}", variable.name, variable.value));
    }
    for name in server.secret_names() {
        lines.push(format!(
            "Secret: {name} (you enter the value in Settings → MCP Servers)"
        ));
    }
    lines.join("\n")
}

/// `word` as a shell would need it, so arguments with spaces or quotes read unambiguously.
fn shell_word(word: &str) -> String {
    let plain = !word.is_empty()
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./:@=+,%".contains(c));
    if plain {
        word.to_owned()
    } else {
        format!("'{}'", word.replace('\'', r"'\''"))
    }
}

/// What the agent hears once the server was added: new chats get it, and which secrets the
/// user still has to enter.
pub(crate) fn applied_note(server: &UserMcpServer) -> String {
    let secrets: Vec<&str> = server.secret_names().collect();
    let mut note = String::from("Added. New chats get the server; running chats do not.");
    if !secrets.is_empty() {
        let _ = write!(
            note,
            " The secret variable(s) {} still need a value: the user enters it in Settings → MCP Servers.",
            secrets.join(", ")
        );
    }
    note
}

#[cfg(test)]
mod tests;
