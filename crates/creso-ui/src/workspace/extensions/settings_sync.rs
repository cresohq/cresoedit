//! Keeps the settings of this window's extensions in line with the config and the open project,
//! and sends changed values to running sessions. Extensions without `[[settings]]` have no
//! [`LiveSettings`], so nothing here does any work for them.

use creso_extensions::addons::AddonRuntime;
use creso_extensions::addons::settings::LiveSettings;
use gpui_kit::App;

use crate::workspace::CresoWorkspace;

/// Settings of the enabled extensions of this window that declare any.
pub(crate) fn declared(ws: &CresoWorkspace) -> impl Iterator<Item = &LiveSettings> {
    ws.extensions
        .addons
        .installed()
        .iter()
        .filter(|addon| addon.enabled)
        .filter_map(|addon| match &addon.runtime {
            Some(AddonRuntime::Extension(runtime)) => runtime.settings(),
            _ => None,
        })
}

/// The installed add-ons of this window, or `None` until they were read successfully.
pub(crate) fn installed(
    ws: &CresoWorkspace,
) -> Option<&[creso_extensions::addons::InstalledAddon]> {
    ws.extensions
        .addons
        .inventory_loaded()
        .then(|| ws.extensions.addons.installed())
}

/// The enabled extensions with settings or MCP servers, by name, for Settings → Extensions.
pub(crate) fn page_entries(ws: &CresoWorkspace) -> Vec<crate::extension_settings::ExtensionEntry> {
    let mut entries: Vec<_> = ws
        .extensions
        .addons
        .installed()
        .iter()
        .filter(|addon| {
            addon.enabled
                && !(addon.manifest.settings.is_empty() && addon.manifest.mcp_servers.is_empty())
        })
        .filter(|addon| matches!(addon.runtime, Some(AddonRuntime::Extension(_))))
        .map(|addon| crate::extension_settings::ExtensionEntry {
            id: addon.manifest.id.clone(),
            name: addon.manifest.name.clone(),
            schema: addon.manifest.settings.clone(),
            mcp_servers: addon.manifest.mcp_servers.clone(),
        })
        .collect();
    entries.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));
    entries
}

/// The open project's folder as stored in the config.
pub(crate) fn project_key(ws: &CresoWorkspace) -> Option<String> {
    ws.explorer
        .root_path()
        .map(|root| root.to_string_lossy().into_owned())
}

/// Copies the stored values of every extension with settings from the config and tells running
/// sessions about the ones that changed. Cheap: small map clones on the UI thread, resolving
/// (and reading secrets) on the background executor.
pub(crate) fn apply(ws: &CresoWorkspace, cx: &mut App) {
    crate::extension_mcp::publish(ws, false, cx);
    crate::extension_mcp::user::publish(ws, false, cx);
    let root = project_key(ws);
    let stored = &ws.config.extension_settings;
    let changed: Vec<LiveSettings> = declared(ws)
        .filter(|live| {
            let id = live.extension();
            let global = stored.global(id).cloned().unwrap_or_default();
            let project = root
                .as_deref()
                .and_then(|root| stored.project(root, id))
                .cloned()
                .unwrap_or_default();
            live.set_stored(global, project)
        })
        .cloned()
        .collect();
    push(ws, changed, cx);
}

/// Sends the current values of `extension` to its running sessions, after a secret changed.
pub(crate) fn push_extension(ws: &CresoWorkspace, extension: &str, cx: &mut App) {
    crate::extension_mcp::publish(ws, true, cx);
    let settings = declared(ws)
        .filter(|live| live.extension() == extension)
        .cloned()
        .collect();
    push(ws, settings, cx);
}

fn push(ws: &CresoWorkspace, settings: Vec<LiveSettings>, cx: &App) {
    if settings.is_empty() {
        return;
    }
    let window = ws.window_id.as_u64();
    let registries = [
        ws.extensions.views.registry(),
        ws.extensions.targets.clone(),
        ws.extensions.custom_editors.registry(),
        ws.extensions.language_tools.registry(),
    ];
    // Sessions that start later read the values in their handshake.
    let running: Vec<LiveSettings> = settings
        .into_iter()
        .filter(|live| {
            registries
                .iter()
                .any(|registry| registry.has_session(window, live.extension()))
        })
        .collect();
    if running.is_empty() {
        return;
    }
    cx.background_executor()
        .spawn(async move {
            for live in running {
                live.send_current(|values| {
                    for registry in &registries {
                        registry.push_settings(window, live.extension(), values);
                    }
                });
            }
        })
        .detach();
}
