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
use std::path::PathBuf;
use std::sync::Arc;

use creso_chats_client::protocol::{OfferedServer, OfferedServers};
use creso_extensions::addons::AddonRuntime;
use creso_extensions::addons::NativeExtension;
use creso_extensions::addons::mcp_servers::{EnvSource, McpServerContribution};
use creso_extensions::addons::settings::{SecretStore, SettingType, StoredValues};
use creso_kit::{App, BorrowAppContext as _, Global};
use creso_ui_agents::chats;

use self::model::{
    Offered, PreparedServer, Secrets, enabled_servers, fingerprint_with_builtin, launches,
};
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

/// How sessions start the enabled servers, worked out when one of them changes.
#[derive(Debug, Default)]
struct Offers {
    everywhere: OfferedServers,
    projects: BTreeMap<PathBuf, OfferedServers>,
}

impl Global for Offers {}

/// The enabled servers for sessions of any project, and of the projects with settings or
/// servers of their own. Reads memory only.
pub(crate) fn offered(cx: &App) -> (OfferedServers, BTreeMap<PathBuf, OfferedServers>) {
    cx.try_global::<Offers>().map_or_default(|offers| {
        let Offers {
            everywhere,
            projects,
        } = offers;
        (everywhere.clone(), projects.clone())
    })
}

/// How a session of the project at `folder` starts `extension` and `user` servers.
fn offer(
    extension: &[PreparedServer],
    user: &[user_model::PreparedUserServer],
    folder: &str,
) -> OfferedServers {
    let own = user_model::user_launches(user, folder);
    let mut attached = user_model::combine(launches(extension, folder), own);
    // `cresoedit` is reserved across all launch, label, and fingerprint paths.
    attached.retain(|item| item.server.key != creso_agents::creso_mcp::CRESOEDIT_MCP_SERVER_KEY);
    OfferedServers {
        fingerprints: (
            fingerprint_with_builtin(&attached, false),
            fingerprint_with_builtin(&attached, true),
        ),
        servers: attached
            .into_iter()
            .map(|item| OfferedServer {
                label: item.label,
                server: item.server,
            })
            .collect(),
    }
}

/// Works out again how sessions start the servers and tells the chat logic.
fn offer_again(cx: &mut App) {
    let extension = cx.try_global::<ExtensionMcpServers>();
    let extension = extension.map_or_else(Arc::default, |servers| Arc::clone(&servers.prepared));
    let user = cx.try_global::<user::UserMcpServers>();
    let user = user.map_or_else(Arc::default, |servers| Arc::clone(&servers.prepared));
    let folders = extension.iter().flat_map(|server| server.projects.keys());
    let folders = folders.chain(user.iter().flat_map(|server| &server.projects));
    let projects = folders
        .map(|folder| (PathBuf::from(folder), offer(&extension, &user, folder)))
        .collect();
    cx.set_global(Offers {
        everywhere: offer(&extension, &user, ""),
        projects,
    });
    chats::about_changed(cx);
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
    offer_again(cx);
}
