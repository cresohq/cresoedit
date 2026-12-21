//! The `mcp_server` change of `propose_changes`: a new command-based MCP server the user adds
//! by confirming it. Only offered while Settings → Agents → Setup changes → **Allow agents to
//! propose MCP servers** is on, and never to unattended runs.
//!
//! Shape only: whether the key is free and the command valid is checked by the UI against the
//! user's servers and the extension servers.

use serde_json::Value;

use super::Fields;

/// Where a proposed MCP server applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum McpServerScope {
    /// Only the project of the proposing chat (the default).
    Project,
    /// Every project.
    Global,
}

/// One environment variable of a proposed MCP server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum McpEnvRequest {
    /// A plain variable with its value.
    Plain {
        /// Variable name.
        name: String,
        /// Its value.
        value: String,
    },
    /// A secret variable: the agent only names it, the user enters the value in Settings.
    Secret {
        /// Variable name.
        name: String,
    },
}

impl McpEnvRequest {
    /// The variable's name.
    #[must_use]
    pub fn name(&self) -> &str {
        match self {
            Self::Plain { name, .. } | Self::Secret { name } => name,
        }
    }
}

/// Reads an `mcp_server` change into its fields: key, command, arguments, environment, scope.
pub(super) fn parse(fields: &Fields<'_>) -> Result<super::ChangeRequest, String> {
    let key = fields.required("key")?.trim().to_owned();
    let command = fields.required("command")?.trim().to_owned();
    let args = match fields.0.get("args") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(args)) => args
            .iter()
            .map(|arg| {
                let arg = arg
                    .as_str()
                    .ok_or("Every entry of `args` must be a string.")?;
                super::check_length("args", arg)?;
                Ok(arg.to_owned())
            })
            .collect::<Result<Vec<_>, String>>()?,
        Some(_) => return Err(String::from("`args` must be a list of strings.")),
    };
    let env = match fields.0.get("env") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(env)) => env.iter().map(env_entry).collect::<Result<Vec<_>, _>>()?,
        Some(_) => {
            return Err(String::from(
                "`env` must be a list of {name, value} or {name, secret: true} objects.",
            ));
        }
    };
    let scope = match fields.text("scope")?.as_deref().map(str::trim) {
        None | Some("project") => McpServerScope::Project,
        Some("global") => McpServerScope::Global,
        Some(other) => {
            return Err(format!(
                "Unknown scope `{other}`: use project (the default) or global."
            ));
        }
    };
    Ok(super::ChangeRequest::McpServer {
        key,
        command,
        args,
        env,
        scope,
    })
}

/// One `env` entry: `{name, value}`, `{name, secret: true}`, or the text `NAME=value`.
fn env_entry(entry: &Value) -> Result<McpEnvRequest, String> {
    if let Some(text) = entry.as_str() {
        let (name, value) = text
            .split_once('=')
            .ok_or_else(|| format!("Write a variable as NAME=value: `{text}`."))?;
        super::check_length("env", value)?;
        return Ok(McpEnvRequest::Plain {
            name: name.trim().to_owned(),
            value: value.trim().to_owned(),
        });
    }
    let fields =
        Fields(entry.as_object().ok_or(
            "Every entry of `env` must be an object {name, value} or {name, secret: true}.",
        )?);
    let name = fields.required("name")?.trim().to_owned();
    let value = fields.text("value")?;
    if fields.flag("secret")? == Some(true) {
        if value.is_some_and(|value| !value.is_empty()) {
            return Err(format!(
                "Do not send the value of the secret {name}: name it only, and the user enters the value in Settings → MCP Servers."
            ));
        }
        return Ok(McpEnvRequest::Secret { name });
    }
    let value = value.ok_or_else(|| {
        format!("The variable {name} needs a `value`, or `secret: true` for the user to enter it.")
    })?;
    Ok(McpEnvRequest::Plain {
        name,
        value: value.trim().to_owned(),
    })
}

/// How the `mcp_server` change reads in the `propose_changes` description.
pub(super) const DESCRIPTION: &str = concat!(
    " mcp_server {key (new lowercase name), command (program: absolute path or a name from PATH such as npx), ",
    "args: [\"-y\", \"@modelcontextprotocol/server-postgres\"], ",
    "env: [{name, value}] for plain variables and [{name, secret: true}] for secrets (never send a secret's value: the user enters it in Settings), ",
    "scope: project (default)|global} adds a new MCP server for new chats; existing servers cannot be changed."
);

#[cfg(test)]
mod tests;
