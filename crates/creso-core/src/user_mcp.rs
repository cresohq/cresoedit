//! MCP servers the user adds under Settings → MCP Servers (`[[user_mcp_servers]]` in `config.toml`).
//!
//! Each server is a stdio program the agent CLI starts: a command, arguments, and environment
//! variables. A variable marked as secret keeps only its name in the config; its value lives in
//! the private credential folder ([`UserMcpSecrets`]). A server is global or limited to one
//! project folder.

mod secrets;
#[cfg(test)]
mod tests;

use serde::{Deserialize, Serialize};
use thiserror::Error;

pub use secrets::UserMcpSecrets;

/// Keys no user server may use: `cresoedit` is CresoEdit's own MCP server.
pub const RESERVED_KEYS: &[&str] = &["cresoedit"];
/// Longest key. Agents name tools `mcp__<key>__<tool>`, and models limit tool names to 64
/// characters.
pub const MAX_KEY: usize = 32;
/// Most user servers.
pub const MAX_SERVERS: usize = 32;
/// Longest command in UTF-8 bytes.
const MAX_COMMAND: usize = 1024;
/// Most arguments of one server.
const MAX_ARGS: usize = 64;
/// Most environment variables of one server.
const MAX_ENV: usize = 32;
/// Longest argument or environment value in UTF-8 bytes.
const MAX_TEXT: usize = 4096;
/// Longest environment variable name.
const MAX_ENV_NAME: usize = 64;

/// One MCP server the user added.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserMcpServer {
    /// Name the agent knows the server by: lowercase letters, digits, and underscores.
    pub key: String,
    /// Program to start: an absolute path or a name the agent looks up in its `PATH`.
    pub command: String,
    /// Arguments of the program.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    /// Environment variables of the server.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub env: Vec<UserMcpEnv>,
    /// Whether new chats get the server. A newly added server starts enabled.
    #[serde(default = "enabled_by_default")]
    pub enabled: bool,
    /// Project folder the server is limited to; `None` for every project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
}

const fn enabled_by_default() -> bool {
    true
}

/// One environment variable of a user server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserMcpEnv {
    /// Variable name, for example `DATABASE_URL`.
    pub name: String,
    /// Its value; always empty for a secret, whose value is in [`UserMcpSecrets`].
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub value: String,
    /// Whether the value is a secret kept out of the config.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub secret: bool,
}

/// Why a user server cannot be saved.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum UserMcpError {
    #[error(
        "Use lowercase letters, digits, and underscores for the name, starting with a letter (at most 32)."
    )]
    InvalidKey,
    #[error("The name “{0}” is reserved for CresoEdit's own MCP server.")]
    ReservedKey(String),
    #[error("Another MCP server is already named “{0}”.")]
    DuplicateKey(String),
    #[error("You can add at most 32 MCP servers.")]
    TooManyServers,
    #[error("Enter the program to start: an absolute path, or a name from PATH such as npx.")]
    InvalidCommand,
    #[error("Use at most 64 arguments of one line each.")]
    InvalidArgs,
    #[error("Use at most 32 environment variables.")]
    TooManyEnv,
    #[error(
        "“{0}” is not a variable name: use uppercase letters, digits, and underscores, starting with a letter or underscore."
    )]
    InvalidEnvName(String),
    #[error("The variable {0} is set twice.")]
    DuplicateEnv(String),
    #[error("The value of {0} must be a single line of at most 4096 bytes.")]
    InvalidEnvValue(String),
}

/// Whether `key` is a valid server key (not checking reserved keys).
pub fn valid_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= MAX_KEY
        && key.starts_with(|c: char| c.is_ascii_lowercase())
        && key
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// Whether `name` is a valid environment variable name.
pub fn valid_env_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_ENV_NAME
        && name.starts_with(|c: char| c.is_ascii_uppercase() || c == '_')
        && name
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

/// Whether `value` can be an environment value or secret: one line of at most 4096 bytes.
pub fn valid_env_value(value: &str) -> bool {
    value.len() <= MAX_TEXT && !value.chars().any(char::is_control)
}

fn valid_command(command: &str) -> bool {
    if command.is_empty()
        || command.len() > MAX_COMMAND
        || command.trim() != command
        || command.chars().any(char::is_control)
    {
        return false;
    }
    // An absolute path may contain spaces; a name from `PATH` is one plain word.
    std::path::Path::new(command).is_absolute()
        || !command
            .chars()
            .any(|c| c.is_whitespace() || c == '/' || c == '\\')
}

impl UserMcpServer {
    /// Checks this server on its own (not against other servers).
    ///
    /// # Errors
    /// Returns the first problem found.
    pub fn validate(&self) -> Result<(), UserMcpError> {
        if RESERVED_KEYS.contains(&self.key.as_str()) {
            return Err(UserMcpError::ReservedKey(self.key.clone()));
        }
        if !valid_key(&self.key) {
            return Err(UserMcpError::InvalidKey);
        }
        if !valid_command(&self.command) {
            return Err(UserMcpError::InvalidCommand);
        }
        if self.args.len() > MAX_ARGS
            || self
                .args
                .iter()
                .any(|arg| arg.len() > MAX_TEXT || arg.chars().any(char::is_control))
        {
            return Err(UserMcpError::InvalidArgs);
        }
        if self.env.len() > MAX_ENV {
            return Err(UserMcpError::TooManyEnv);
        }
        for (index, variable) in self.env.iter().enumerate() {
            if !valid_env_name(&variable.name) {
                return Err(UserMcpError::InvalidEnvName(variable.name.clone()));
            }
            let earlier = self.env.get(..index).unwrap_or_default();
            if earlier.iter().any(|other| other.name == variable.name) {
                return Err(UserMcpError::DuplicateEnv(variable.name.clone()));
            }
            if !valid_env_value(&variable.value) || (variable.secret && !variable.value.is_empty())
            {
                return Err(UserMcpError::InvalidEnvValue(variable.name.clone()));
            }
        }
        Ok(())
    }

    /// Names of the variables whose value is a secret.
    pub fn secret_names(&self) -> impl Iterator<Item = &str> {
        self.env
            .iter()
            .filter(|variable| variable.secret)
            .map(|variable| variable.name.as_str())
    }
}

/// Checks `candidate` before it is saved into `servers`, replacing the server named `replacing`
/// (`None` adds a new one).
///
/// # Errors
/// Returns the first problem found, including a key another server already uses.
pub fn validate_save(
    servers: &[UserMcpServer],
    replacing: Option<&str>,
    candidate: &UserMcpServer,
) -> Result<(), UserMcpError> {
    candidate.validate()?;
    let others = servers
        .iter()
        .filter(|server| Some(server.key.as_str()) != replacing);
    if others.clone().any(|server| server.key == candidate.key) {
        return Err(UserMcpError::DuplicateKey(candidate.key.clone()));
    }
    if replacing.is_none() && others.count() >= MAX_SERVERS {
        return Err(UserMcpError::TooManyServers);
    }
    Ok(())
}

/// The servers new chats may get: enabled, valid, and the first of each key. Invalid entries
/// (edited by hand) are left out with a warning.
pub fn usable(servers: &[UserMcpServer]) -> Vec<UserMcpServer> {
    let mut usable: Vec<UserMcpServer> = Vec::new();
    for server in servers.iter().filter(|server| server.enabled) {
        if let Err(error) = server.validate() {
            tracing::warn!(server = %server.key, %error, "user MCP server left out");
            continue;
        }
        if usable.iter().any(|other| other.key == server.key) {
            tracing::warn!(server = %server.key, "user MCP server left out: the name is used twice");
            continue;
        }
        usable.push(server.clone());
    }
    usable.truncate(MAX_SERVERS);
    usable
}
