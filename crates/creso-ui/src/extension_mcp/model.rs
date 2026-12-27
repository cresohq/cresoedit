//! Pure parts of extension MCP servers: which servers are on, and how a session starts them.

use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::hash::{Hash as _, Hasher as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use creso_agents::McpServer;
use creso_core::config::ExtensionSettings;
use creso_extensions::addons::NativeExtension;
use creso_extensions::addons::mcp_servers::{McpServerContribution, server_key};
use creso_extensions::addons::settings::{SettingContribution, StoredValues, resolve};

/// The MCP servers one installed extension offers.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Offered<'a> {
    pub(crate) extension: &'a str,
    /// Whether the extension itself is enabled.
    pub(crate) enabled: bool,
    pub(crate) servers: &'a [McpServerContribution],
}

/// The servers the user turned on, of enabled extensions that are still installed, in order.
pub(crate) fn enabled_servers<'a>(
    offered: impl IntoIterator<Item = Offered<'a>>,
    stored: &ExtensionSettings,
) -> Vec<(&'a str, &'a McpServerContribution)> {
    offered
        .into_iter()
        .filter(|offer| offer.enabled)
        .flat_map(|offer| {
            offer
                .servers
                .iter()
                .filter(move |server| stored.mcp_enabled(offer.extension, &server.id))
                .map(move |server| (offer.extension, server))
        })
        .collect()
}

/// Secret setting values by setting id. `Debug` shows only the ids.
#[derive(Clone, Default, PartialEq, Eq)]
pub(crate) struct Secrets(pub(crate) BTreeMap<String, String>);

impl fmt::Debug for Secrets {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_set().entries(self.0.keys()).finish()
    }
}

/// One enabled server with everything a session start needs, so starting one reads no files.
#[derive(Debug, Clone)]
pub(crate) struct PreparedServer {
    pub(crate) extension: String,
    pub(crate) version: String,
    pub(crate) server: McpServerContribution,
    /// The extension's extracted executable; `None` when the server declares a `command`.
    pub(crate) executable: Option<PathBuf>,
    /// Keeps the extracted executable on disk while sessions may start the server.
    pub(crate) _keep_alive: Option<Arc<NativeExtension>>,
    pub(crate) schema: Arc<[SettingContribution]>,
    pub(crate) global: StoredValues,
    /// Project overrides by project folder.
    pub(crate) projects: BTreeMap<String, StoredValues>,
    pub(crate) secrets: Secrets,
}

/// One server as a session starts it, and the name the chat shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Attached {
    pub(crate) label: String,
    /// What the server is, without the executable's path: that differs between windows.
    pub(crate) identity: String,
    pub(crate) server: McpServer,
}

/// How a session in project `project` starts `servers`, with unique keys.
pub(crate) fn launches(servers: &[PreparedServer], project: &str) -> Vec<Attached> {
    let mut keys = HashSet::new();
    servers
        .iter()
        .map(|prepared| {
            let settings = resolve(
                &prepared.schema,
                Some(&prepared.global),
                prepared.projects.get(project),
                |id| prepared.secrets.0.get(id).cloned(),
            );
            let executable = prepared
                .executable
                .as_deref()
                .unwrap_or_else(|| Path::new(""));
            let launch = prepared.server.launch(executable, &settings);
            let base = server_key(&prepared.extension, &prepared.server.id);
            let mut key = base.clone();
            let mut suffix = 2_u32;
            while !keys.insert(key.clone()) {
                key = format!("{base}_{suffix}");
                suffix = suffix.saturating_add(1);
            }
            Attached {
                label: prepared.server.name.clone(),
                identity: prepared
                    .server
                    .command
                    .clone()
                    .unwrap_or_else(|| format!("{}@{}", prepared.extension, prepared.version)),
                server: McpServer {
                    key,
                    command: launch.command,
                    args: launch.args,
                    env: launch.env,
                    tool_timeout_secs: None,
                },
            }
        })
        .collect()
}

/// What a chat says about its MCP servers: the attached ones, and that new chats get other ones
/// after a change. `None` when there is nothing to say.
pub(crate) fn chat_label(labels: &[String], changed: bool) -> Option<String> {
    let attached = (!labels.is_empty())
        .then(|| tr!("extensions.extension_mcp.mcp", labels = labels.join(", ")));
    match (attached, changed) {
        (None, false) => None,
        (Some(attached), false) => Some(attached),
        (Some(attached), true) => Some(tr!(
            "extensions.extension_mcp.mcp_servers_changed_new_chats_use_2",
            attached
        )),
        (None, true) => Some(String::from(tr!(
            "extensions.extension_mcp.mcp_servers_changed_new_chats_use"
        ))),
    }
}

/// Fingerprint of what a session was started with, so a later change can be noticed without
/// keeping secret values in the chat. `0` for no servers.
#[cfg(test)]
pub(crate) fn fingerprint(attached: &[Attached]) -> u64 {
    fingerprint_with_builtin(attached, false)
}

/// Fingerprint of the attached extension servers together with whether the built-in CresoEdit
/// MCP server is active (never hashing the per-session token). `0` when neither is attached.
pub(crate) fn fingerprint_with_builtin(attached: &[Attached], builtin_active: bool) -> u64 {
    if attached.is_empty() && !builtin_active {
        return 0;
    }
    let mut hasher = DefaultHasher::new();
    builtin_active.hash(&mut hasher);
    for item in attached {
        item.server.key.hash(&mut hasher);
        item.identity.hash(&mut hasher);
        item.server.args.hash(&mut hasher);
        item.server.env.hash(&mut hasher);
    }
    hasher.finish().max(1)
}
