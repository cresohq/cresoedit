//! MCP servers an extension offers to agent chats (`[[mcp_servers]]`).
//!
//! CresoEdit never talks MCP itself: when a chat starts, it hands the agent CLI how to start each
//! server the user enabled, and the agent runs it. A server is the extension's own executable
//! with `args`, or a `command` the agent looks up in its `PATH` (for example `npx`). Environment
//! values are fixed text or come from the extension's `[[settings]]`, including secrets.

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::path::Path;

use creso_extension_api::settings::Settings;
use serde::Deserialize;
use serde_json::Value;

use super::settings::{MAX_STRING, SettingContribution};
use super::{AddonError, valid_segment};

/// Most servers one extension offers.
pub const MAX_SERVERS: usize = 8;
/// Most arguments of one server.
const MAX_ARGS: usize = 32;
/// Longest argument in UTF-8 bytes.
const MAX_ARG: usize = 1024;
/// Longest `command` in UTF-8 bytes.
const MAX_COMMAND: usize = 128;

/// Where an environment value comes from.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum EnvSource {
    /// Fixed text, for example `"41184"`.
    Text(String),
    /// The effective value of one of the extension's settings: `{ setting = "token" }`.
    Setting {
        /// Id of a `[[settings]]` entry.
        setting: String,
    },
}

/// One `[[mcp_servers]]` entry of an extension manifest.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct McpServerContribution {
    /// Id local to the extension; the user's choice is stored under it.
    pub id: String,
    /// Name shown in Settings → Extensions and in the chat.
    pub name: String,
    /// What the server's tools do, shown under the name.
    pub description: String,
    /// Program the agent starts instead of the extension's own executable, looked up in the
    /// agent's `PATH`.
    #[serde(default)]
    pub command: Option<String>,
    /// Arguments of the program.
    #[serde(default)]
    pub args: Vec<String>,
    /// Environment variables of the server.
    #[serde(default)]
    pub env: BTreeMap<String, EnvSource>,
}

/// How the agent starts one server. `Debug` hides the environment values: they may be secrets.
#[derive(Clone, PartialEq, Eq)]
pub struct McpLaunch {
    /// Program to start.
    pub command: String,
    /// Its arguments.
    pub args: Vec<String>,
    /// Its environment variables; settings without a value are left out.
    pub env: Vec<(String, String)>,
}

impl fmt::Debug for McpLaunch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names: Vec<&str> = self.env.iter().map(|(name, _)| name.as_str()).collect();
        f.debug_struct("McpLaunch")
            .field("command", &self.command)
            .field("args", &self.args)
            .field("env", &names)
            .finish()
    }
}

impl McpServerContribution {
    /// How to start the server: `executable` is the extension's extracted executable, used when
    /// the server declares no `command`; `settings` are the extension's effective values.
    pub fn launch(&self, executable: &Path, settings: &Settings) -> McpLaunch {
        let env = self
            .env
            .iter()
            .filter_map(|(name, source)| {
                let value = match source {
                    EnvSource::Text(text) => text.clone(),
                    EnvSource::Setting { setting } => env_text(settings.get(setting)?)?,
                };
                Some((name.clone(), value))
            })
            .collect();
        McpLaunch {
            command: self
                .command
                .clone()
                .unwrap_or_else(|| executable.to_string_lossy().into_owned()),
            args: self.args.clone(),
            env,
        }
    }

    /// Whether any environment value comes from a setting.
    pub fn uses_settings(&self) -> bool {
        self.env
            .values()
            .any(|source| matches!(source, EnvSource::Setting { .. }))
    }

    fn validate(&self, settings: &[SettingContribution]) -> Result<(), &'static str> {
        if !valid_segment(&self.id) {
            return Err("ids use lowercase letters, digits and hyphens (at most 64)");
        }
        if invalid_text(&self.name, 100) {
            return Err("the name must be a short single line");
        }
        if invalid_text(&self.description, 500) {
            return Err("the description must be a single line of at most 500 bytes");
        }
        if self.command.as_deref().is_some_and(|command| {
            command.is_empty()
                || command.len() > MAX_COMMAND
                || command
                    .chars()
                    .any(|c| c.is_control() || c.is_whitespace() || c == '/' || c == '\\')
        }) {
            return Err("command must be a program name such as `npx`, without a path");
        }
        if self.args.len() > MAX_ARGS
            || self
                .args
                .iter()
                .any(|arg| arg.len() > MAX_ARG || arg.chars().any(char::is_control))
        {
            return Err("use at most 32 single-line arguments of at most 1024 bytes");
        }
        let names: Vec<String> = self.env.keys().cloned().collect();
        if !crate::environment::valid_list(&names) {
            return Err("env takes at most 16 uppercase variable names");
        }
        for source in self.env.values() {
            match source {
                EnvSource::Text(text)
                    if text.len() > MAX_STRING || text.chars().any(char::is_control) =>
                {
                    return Err("env values must be single lines of at most 4096 bytes");
                }
                EnvSource::Setting { setting }
                    if !settings.iter().any(|declared| declared.id == *setting) =>
                {
                    return Err("env names a setting the extension does not declare");
                }
                EnvSource::Text(_) | EnvSource::Setting { .. } => {}
            }
        }
        Ok(())
    }
}

/// Checks the `[[mcp_servers]]` of a `kind = "extension"` manifest.
pub(super) fn validate(
    servers: &[McpServerContribution],
    settings: &[SettingContribution],
) -> Result<(), AddonError> {
    if servers.len() > MAX_SERVERS {
        return Err(AddonError::Invalid(
            "an extension offers at most 8 MCP servers",
        ));
    }
    let mut ids = HashSet::new();
    for (index, server) in servers.iter().enumerate() {
        let reason = if ids.insert(server.id.as_str()) {
            server.validate(settings).err()
        } else {
            Some("the id is used twice")
        };
        if let Some(reason) = reason {
            return Err(super::manifest::field(
                format!("mcp_servers[{index}]"),
                reason,
            ));
        }
    }
    Ok(())
}

/// Name the agent knows a server by, for example `joplin_notes`.
///
/// For server `notes` of `creso.joplin`. Lowercase letters, digits and underscores, so it is
/// valid in tool names and as a Codex config key. Callers make it unique within a session.
pub fn server_key(extension: &str, server: &str) -> String {
    // Agents name tools `mcp__<key>__<tool>`, and models limit tool names to 64 characters.
    let package: String = extension
        .rsplit('.')
        .next()
        .unwrap_or(extension)
        .chars()
        .take(16)
        .collect();
    let server: String = server.chars().take(24).collect();
    format!("{package}_{server}")
        .chars()
        .map(|c| {
            if c.is_ascii_lowercase() || c.is_ascii_digit() {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// A setting value as environment text: strings as they are, numbers and booleans spelled out.
fn env_text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Bool(flag) => Some(flag.to_string()),
        Value::Number(number) => Some(number.to_string()),
        Value::Null | Value::Array(_) | Value::Object(_) => None,
    }
}

fn invalid_text(text: &str, max: usize) -> bool {
    text.trim().is_empty() || text.len() > max || text.chars().any(char::is_control)
}
