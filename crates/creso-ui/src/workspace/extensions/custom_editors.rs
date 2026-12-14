//! Which installed extensions offer custom editors (`ui.editors`).

use std::sync::Arc;

use creso_extensions::addons::AddonRuntime;
use creso_extensions::editors::ExtensionEditors;
use gpui_kit::App;

use crate::workspace::CresoWorkspace;
use crate::workspace::custom_editor::OfferedEditors;

/// Whether the first add-on inventory is still loading (it neither arrived nor failed).
pub(in crate::workspace) const fn inventory_pending(ws: &CresoWorkspace) -> bool {
    ws.extensions.addons.inventory_pending()
}

/// Whether an installed extension with `id` cannot run until it is updated (for example
/// PDF Viewer 1.x, whose kind is retired).
pub(in crate::workspace) fn needs_update(ws: &CresoWorkspace, id: &str) -> bool {
    ws.extensions
        .addons
        .find(id)
        .is_some_and(|addon| !addon.manifest.compatible())
}

/// Replaces the offered editors after the add-on inventory changed. Starts no process, and
/// does nothing while no extension offers editors.
pub(in crate::workspace) fn rebuild(ws: &mut CresoWorkspace, cx: &mut App) {
    let tabs = &ws.extensions.custom_editors;
    let registry = tabs.registry();
    let window = ws.window_id.as_u64();
    let providers: Vec<OfferedEditors> = ws
        .extensions
        .addons
        .installed()
        .iter()
        .filter(|addon| addon.enabled)
        .filter_map(|addon| match &addon.runtime {
            Some(AddonRuntime::Extension(runtime)) if !runtime.editors().is_empty() => {
                Some(OfferedEditors {
                    name: addon.manifest.name.clone(),
                    version: addon.manifest.version.to_string(),
                    editors: Arc::new(
                        ExtensionEditors::new(
                            window,
                            &addon.manifest.id,
                            runtime.session_program(),
                            runtime.editors(),
                            Arc::clone(&registry),
                        )
                        .with_recovery(ws.config.extension_editor_recovery),
                    ),
                })
            }
            _ => None,
        })
        .collect();
    if providers.is_empty() && !tabs.any() {
        return;
    }
    ws.extensions.custom_editors.set_providers(providers, cx);
}
