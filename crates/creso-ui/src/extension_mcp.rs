//! MCP servers that extensions offer to agent chats (`[[mcp_servers]]`), together with the
//! user's own servers from Settings → MCP Servers ([`user`]).
//!
//! The servers the user turned on under Settings → Extensions are prepared off the UI thread
//! (the extension's executable extracted, secrets read) into the [`ExtensionMcpServers`] global.
//! A chat session that starts reads that global only, so starting one touches no files. Running
//! sessions keep the servers they started with; after a change their chat says so.
//!
//! Unused means free: without an enabled server, nothing is prepared and no global is written.

mod model;
#[cfg(test)]
mod tests;
pub(crate) mod user;
mod user_model;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use creso_agents::SessionLaunchSpec;
use creso_extensions::addons::AddonRuntime;
use creso_extensions::addons::NativeExtension;
use creso_extensions::addons::mcp_servers::{EnvSource, McpServerContribution};
use creso_extensions::addons::settings::{SecretStore, SettingType, StoredValues};
use creso_kit::{App, BorrowAppContext as _, Global};
use creso_ui_agents::editor::AppChats as _;

use self::model::{
    Offered, PreparedServer, Secrets, enabled_servers, fingerprint_with_builtin, launches,
};
use crate::agent_registry::AgentRegistry;
use crate::workspace::CresoWorkspace;

/// The enabled servers, ready for sessions to start.
#[derive(Debug, Default)]
pub(crate) struct ExtensionMcpServers {
    /// What the last preparation was asked for, so unchanged inputs are skipped.
    inputs: Vec<Input>,
    /// Counts preparations; only the newest one is applied.
    requested: u64,
    prepared: Arc<[PreparedServer]>,
}

impl Global for ExtensionMcpServers {}

/// One server to prepare, compared to skip work when nothing changed.
#[derive(Debug, Clone, PartialEq)]
struct Input {
    extension: String,
    /// Installed version, so an update prepares the server again.
    version: String,
    /// Development folder the extension runs from, if any.
    development: Option<PathBuf>,
    server: McpServerContribution,
    global: StoredValues,
    projects: BTreeMap<String, StoredValues>,
}

pub(crate) use creso_ui_agents::host::SessionMcp;

/// Adds the enabled extension and user servers and (when active) the built-in `cresoedit` MCP server to
/// `spec`, returning what the chat shows. Reads memory only.
pub(crate) fn attach(
    spec: &mut SessionLaunchSpec,
    project: &Path,
    run_cwd: &Path,
    chat_id: &str,
    cx: &App,
) -> SessionMcp {
    let attached = project_attached(project, cx);
    spec.mcp_servers = attached.iter().map(|item| item.server.clone()).collect();
    let access = crate::creso_mcp::attach_builtin(spec, project, run_cwd, chat_id, cx);
    // The fingerprint follows the read-only tools only: a chat's own delegation switch is no
    // server change to report.
    let builtin = access.inspect;
    SessionMcp {
        // Keep the built-in CresoEdit server silent in the chat header; show only external servers.
        labels: attached.iter().map(|item| item.label.clone()).collect(),
        server_labels: attached
            .iter()
            .map(|item| (item.server.key.clone(), item.label.clone()))
            .collect(),
        fingerprint: fingerprint_with_builtin(&attached, builtin),
        builtin_attached: !access.is_empty(),
        delegate_wanted: crate::creso_mcp::delegation_wanted(project, chat_id, cx),
        delegation_tools: if access.delegate {
            creso_ui_agents::host::DelegationTools::Attached
        } else {
            creso_ui_agents::host::DelegationTools::Missing
        },
    }
}

/// How a session of the project at `project` starts the extension and user servers that apply
/// to it, without the reserved built-in key. None for projects on an SSH host: their agent runs
/// there, where the servers' programs do not exist. Reads memory only.
fn project_attached(project: &Path, cx: &App) -> Vec<model::Attached> {
    if creso_ssh::RemotePath::parse(project).is_some() {
        return Vec::new();
    }
    let folder = project.to_string_lossy();
    let extension = cx
        .try_global::<ExtensionMcpServers>()
        .filter(|servers| !servers.prepared.is_empty())
        .map_or_default(|servers| launches(&servers.prepared, &folder));
    let own = cx
        .try_global::<user::UserMcpServers>()
        .filter(|servers| !servers.prepared.is_empty())
        .map_or_default(|servers| user_model::user_launches(&servers.prepared, &folder));
    let mut attached = user_model::combine(extension, own);
    // `cresoedit` is reserved across all launch, label, and fingerprint paths.
    attached.retain(|item| item.server.key != creso_agents::creso_mcp::CRESOEDIT_MCP_SERVER_KEY);
    attached
}

/// Prepares the servers `ws` has turned on when they changed. `secrets_changed` prepares them
/// again although the config did not change, after a secret of `ws`'s extensions changed.
pub(crate) fn publish(ws: &CresoWorkspace, secrets_changed: bool, cx: &mut App) {
    let stored = &ws.config.extension_settings;
    // A window that has not read its extensions would take every server away.
    let Some(installed) = crate::workspace::installed_addons(ws) else {
        return;
    };
    let offered = installed.iter().filter_map(|addon| match &addon.runtime {
        Some(AddonRuntime::Extension(_)) if !addon.manifest.mcp_servers.is_empty() => {
            Some(Offered {
                extension: &addon.manifest.id,
                enabled: addon.enabled,
                servers: &addon.manifest.mcp_servers,
            })
        }
        _ => None,
    });
    let mut jobs = Vec::new();
    for (extension, server) in enabled_servers(offered, stored) {
        let Some(addon) = installed
            .iter()
            .find(|addon| addon.manifest.id == extension)
        else {
            continue;
        };
        let Some(AddonRuntime::Extension(runtime)) = &addon.runtime else {
            continue;
        };
        let input = Input {
            extension: extension.to_owned(),
            version: addon.manifest.version.to_string(),
            development: addon.development.clone(),
            server: server.clone(),
            global: stored.global(extension).cloned().unwrap_or_default(),
            projects: stored
                .projects
                .iter()
                .filter_map(|(root, values)| Some((root.clone(), values.get(extension)?.clone())))
                .collect(),
        };
        jobs.push((input, Arc::clone(runtime), addon.manifest.settings.clone()));
    }
    let inputs: Vec<Input> = jobs.iter().map(|(input, _, _)| input.clone()).collect();
    let unchanged = cx
        .try_global::<ExtensionMcpServers>()
        .map_or(inputs.is_empty(), |current| {
            (inputs.is_empty() || !secrets_changed) && current.inputs == inputs
        });
    if unchanged {
        return;
    }
    let servers = cx.default_global::<ExtensionMcpServers>();
    servers.inputs = inputs;
    servers.requested = servers.requested.wrapping_add(1);
    let requested = servers.requested;
    if jobs.is_empty() {
        apply(requested, Vec::new(), cx);
        return;
    }
    let task = cx.background_executor().spawn(async move { prepare(jobs) });
    cx.spawn(async move |cx| {
        let prepared = task.await;
        cx.update(|cx| apply(requested, prepared, cx));
    })
    .detach();
}

/// Extracts the executables and reads the secrets the servers use. Blocking: runs on the
/// background executor.
#[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
fn prepare(
    jobs: Vec<(
        Input,
        Arc<NativeExtension>,
        Vec<creso_extensions::addons::settings::SettingContribution>,
    )>,
) -> Vec<PreparedServer> {
    let store = SecretStore::for_user();
    jobs.into_iter()
        .filter_map(|(input, runtime, schema)| {
            // A server with its own `command` does not need the extension's executable.
            let executable = if input.server.command.is_some() {
                None
            } else {
                let path = runtime
                    .executable()
                    .inspect_err(|error| {
                        tracing::warn!(
                            extension = %input.extension,
                            server = %input.server.id,
                            %error,
                            "MCP server left out: the extension's executable is not available"
                        );
                    })
                    .ok()?;
                Some(path)
            };
            let secrets = read_secrets(&input, &schema, store.as_ref());
            // Sessions look projects up by their canonical folder.
            let mut projects = input.projects.clone();
            for (root, values) in &input.projects {
                if let Ok(canonical) = std::fs::canonicalize(root) {
                    projects
                        .entry(canonical.to_string_lossy().into_owned())
                        .or_insert_with(|| values.clone());
                }
            }
            Some(PreparedServer {
                extension: input.extension,
                version: input.version,
                server: input.server,
                executable,
                _keep_alive: Some(runtime),
                schema: schema.into(),
                global: input.global,
                projects,
                secrets,
            })
        })
        .collect()
}

/// The stored secrets that `input`'s environment names.
fn read_secrets(
    input: &Input,
    schema: &[creso_extensions::addons::settings::SettingContribution],
    store: Option<&SecretStore>,
) -> Secrets {
    let Some(store) = store else {
        return Secrets::default();
    };
    let values = input
        .server
        .env
        .values()
        .filter_map(|source| match source {
            EnvSource::Setting { setting } => Some(setting),
            EnvSource::Text(_) => None,
        })
        .filter(|id| {
            schema
                .iter()
                .any(|setting| setting.id == **id && setting.kind == SettingType::Secret)
        })
        .filter_map(|id| {
            let value = store
                .read(&input.extension, id)
                .inspect_err(|error| {
                    tracing::warn!(extension = %input.extension, setting = %id, %error, "could not read an extension secret");
                })
                .ok()??;
            Some((id.clone(), value))
        })
        .collect();
    Secrets(values)
}

/// Stores the newest preparation and marks chats whose servers no longer match.
fn apply(requested: u64, prepared: Vec<PreparedServer>, cx: &mut App) {
    let current = cx
        .try_global::<ExtensionMcpServers>()
        .is_some_and(|servers| servers.requested == requested);
    if !current {
        return;
    }
    cx.update_global::<ExtensionMcpServers, _>(|servers, _| {
        servers.prepared = prepared.into();
    });
    mark_changed_sessions(cx);
}

/// Sets `mcp_changed` on running chats whose servers differ from what a new session would get.
pub(crate) fn mark_changed_sessions(cx: &mut App) {
    let builtin_active = crate::creso_mcp::is_active(cx);
    let Some(registry) = cx.chat_state::<AgentRegistry>() else {
        return;
    };
    let changes: Vec<(PathBuf, Vec<(creso_agents::LocalSessionId, bool)>)> = registry
        .workspaces
        .iter()
        .filter_map(|(cwd, runtime)| {
            let local_builtin = builtin_active && creso_ssh::RemotePath::parse(cwd).is_none();
            let attached = project_attached(cwd, cx);
            let now = fingerprint_with_builtin(&attached, local_builtin);
            let sessions: Vec<_> = runtime
                .sessions
                .iter()
                .filter(|session| {
                    !session.ephemeral && session.hub_connected && session.target.is_none()
                })
                .filter_map(|session| {
                    let changed = session.mcp.fingerprint != now;
                    (session.mcp_changed != changed).then_some((session.local_id, changed))
                })
                .collect();
            (!sessions.is_empty()).then(|| (cwd.clone(), sessions))
        })
        .collect();
    if changes.is_empty() {
        return;
    }
    cx.update_chat_state::<AgentRegistry, _>(|registry, _| {
        for (cwd, sessions) in &changes {
            let Some(runtime) = registry.workspaces.get_mut(cwd) else {
                continue;
            };
            for (local_id, changed) in sessions {
                if let Some(session) = runtime.session_mut(*local_id) {
                    session.mcp_changed = *changed;
                }
            }
        }
    });
    for (cwd, _) in changes {
        AgentRegistry::notify_workspace_windows(&cwd, &mut cx.chats());
    }
}
