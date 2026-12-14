//! Removing an installed extension. One that declares settings asks first, because its stored
//! settings and secrets are deleted with it.

use creso_extensions::addons::settings::SecretStore;
use gpui_kit::{Context, PromptLevel, Window};

use crate::workspace::CresoWorkspace;

/// Removes extension `id`, after a confirmation when it declares settings.
pub(super) fn remove(
    ws: &mut CresoWorkspace,
    id: String,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let Some(name) = ws
        .extensions
        .addons
        .find(&id)
        .filter(|addon| !addon.manifest.settings.is_empty())
        .map(|addon| addon.manifest.name.clone())
    else {
        ws.change_addons(window, cx, move |store| store.remove(&id));
        return;
    };
    let answer = window.prompt(
        PromptLevel::Warning,
        &format!("Remove “{name}”?"),
        Some("Its settings and the secrets stored for it are deleted too."),
        &["Cancel", "Remove"],
        cx,
    );
    cx.spawn_in(window, async move |this, cx| {
        if !matches!(answer.await, Ok(1)) {
            return;
        }
        let _ = this.update_in(cx, |ws, window, cx| {
            ws.config.extension_settings.remove_extension(&id);
            ws.persist_config_async(cx);
            let secrets = SecretStore::for_user();
            ws.change_addons(window, cx, move |store| {
                store.remove(&id)?;
                if let Some(secrets) = secrets {
                    secrets.remove_extension(&id)?;
                }
                Ok(())
            });
        });
    })
    .detach();
}
