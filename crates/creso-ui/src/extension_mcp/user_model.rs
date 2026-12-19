//! Pure parts of the user's own MCP servers (Settings → MCP Servers): which project gets which
//! server, and how they join the extension servers.

use std::collections::HashSet;

use creso_agents::McpServer;
use creso_core::user_mcp::UserMcpServer;

use super::model::{Attached, Secrets};

#[cfg(test)]
mod tests;

/// One enabled user server with its secrets read, so starting a chat reads no files.
#[derive(Debug, Clone)]
pub(crate) struct PreparedUserServer {
    pub(crate) server: UserMcpServer,
    /// Spellings of the project folder the server is limited to (as stored and canonical);
    /// empty for a global server.
    pub(crate) projects: Vec<String>,
    /// Secret values by variable name.
    pub(crate) secrets: Secrets,
}

/// How a session of the project at `project` (its canonical folder) starts the user servers
/// that apply to it. A secret without a stored value is left out of the environment.
pub(crate) fn user_launches(servers: &[PreparedUserServer], project: &str) -> Vec<Attached> {
    servers
        .iter()
        .filter(|prepared| {
            prepared.server.project.is_none()
                || prepared.projects.iter().any(|folder| folder == project)
        })
        .map(|prepared| {
            let server = &prepared.server;
            let env = server
                .env
                .iter()
                .filter_map(|variable| {
                    let value = if variable.secret {
                        prepared.secrets.0.get(&variable.name)?.clone()
                    } else {
                        variable.value.clone()
                    };
                    Some((variable.name.clone(), value))
                })
                .collect();
            Attached {
                label: server.key.clone(),
                identity: format!("user:{}", server.command),
                server: McpServer {
                    key: server.key.clone(),
                    command: server.command.clone(),
                    args: server.args.clone(),
                    env,
                    tool_timeout_secs: None,
                },
            }
        })
        .collect()
}

/// The extension servers and then the user servers. An extension server whose key a user server
/// also uses is left out: the user's own entry wins, so no session gets two servers of one name.
pub(crate) fn combine(extension: Vec<Attached>, user: Vec<Attached>) -> Vec<Attached> {
    if user.is_empty() {
        return extension;
    }
    let keys: HashSet<&str> = user.iter().map(|item| item.server.key.as_str()).collect();
    let mut combined: Vec<Attached> = extension
        .into_iter()
        .filter(|item| {
            let taken = keys.contains(item.server.key.as_str());
            if taken {
                tracing::debug!(
                    server = %item.server.key,
                    "extension MCP server replaced by the user's server of the same name"
                );
            }
            !taken
        })
        .collect();
    combined.extend(user);
    combined
}
