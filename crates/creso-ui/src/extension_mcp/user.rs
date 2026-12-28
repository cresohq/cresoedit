//! The user's own MCP servers (Settings → MCP Servers), prepared off the UI thread (secrets read,
//! project folders resolved) into the [`UserMcpServers`] global, next to the extension servers.
//!
//! Unused means free: without an enabled user server, nothing is prepared and no global is
//! written.

use std::sync::Arc;

use creso_core::user_mcp::{UserMcpSecrets, UserMcpServer, usable};
use creso_kit::{App, BorrowAppContext as _, Global};

use super::model::Secrets;
use super::user_model::PreparedUserServer;
use crate::workspace::CresoWorkspace;

/// The enabled user servers, ready for sessions to start.
#[derive(Debug, Default)]
pub(crate) struct UserMcpServers {
    /// What the last preparation was asked for, so unchanged inputs are skipped.
    inputs: Vec<UserMcpServer>,
    /// Counts preparations; only the newest one is applied.
    requested: u64,
    pub(super) prepared: Arc<[PreparedUserServer]>,
}

impl Global for UserMcpServers {}

/// Prepares the user servers of `ws`'s config when they changed. `secrets_changed` prepares them
/// again although the config did not change, after a secret was stored or removed.
pub(crate) fn publish(ws: &CresoWorkspace, secrets_changed: bool, cx: &mut App) {
    let inputs = usable(&ws.config.user_mcp_servers);
    let unchanged = cx
        .try_global::<UserMcpServers>()
        .map_or(inputs.is_empty(), |current| {
            (inputs.is_empty() || !secrets_changed) && current.inputs == inputs
        });
    if unchanged {
        return;
    }
    let servers = cx.default_global::<UserMcpServers>();
    servers.inputs.clone_from(&inputs);
    servers.requested = servers.requested.wrapping_add(1);
    let requested = servers.requested;
    if inputs.is_empty() {
        apply(requested, Vec::new(), cx);
        return;
    }
    let task = cx
        .background_executor()
        .spawn(async move { prepare(inputs) });
    cx.spawn(async move |cx| {
        let prepared = task.await;
        cx.update(|cx| apply(requested, prepared, cx));
    })
    .detach();
}

/// Reads the secrets and canonical project folders of `servers`. Blocking: runs on the
/// background executor.
#[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
fn prepare(servers: Vec<UserMcpServer>) -> Vec<PreparedUserServer> {
    let store = UserMcpSecrets::for_user();
    servers
        .into_iter()
        .map(|server| {
            let secrets = store.as_ref().map_or_default(|store| {
                server
                    .secret_names()
                    .filter_map(|name| {
                        let value = store
                            .read(&server.key, name)
                            .inspect_err(|error| {
                                tracing::warn!(server = %server.key, variable = %name, %error, "could not read an MCP server secret");
                            })
                            .ok()??;
                        Some((name.to_owned(), value))
                    })
                    .collect()
            });
            // Sessions look projects up by their canonical folder.
            let projects = server.project.iter().fold(Vec::new(), |mut projects, root| {
                projects.push(root.clone());
                if let Ok(canonical) = std::fs::canonicalize(root) {
                    projects.push(canonical.to_string_lossy().into_owned());
                }
                projects
            });
            PreparedUserServer {
                server,
                projects,
                secrets: Secrets(secrets),
            }
        })
        .collect()
}

/// Stores the newest preparation and marks chats whose servers no longer match.
fn apply(requested: u64, prepared: Vec<PreparedUserServer>, cx: &mut App) {
    let current = cx
        .try_global::<UserMcpServers>()
        .is_some_and(|servers| servers.requested == requested);
    if !current {
        return;
    }
    cx.update_global::<UserMcpServers, _>(|servers, _| {
        servers.prepared = prepared.into();
    });
    super::mark_changed_sessions(cx);
}
