//! Removing an installed extension. One that declares settings asks first, because its stored
//! settings and secrets are deleted with it.

use creso_extensions::addons::settings::SecretStore;
use creso_kit::{Context, Window};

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
    let answer = crate::modals::ConfirmDialog::new(
        "extension-remove",
        tr!("extensions.remove.remove", name),
    )
    .detail(tr!("extensions.remove.its_settings_and_the_secrets_stored"))
    .secondary(tr!("common.cancel"))
    .danger(tr!("common.remove"))
    .open(window, cx);
    cx.spawn_in(window, async move |this, cx| {
        if answer.await != Some(1) {
            return;
        }
        let _ = this.update_in(cx, |ws, window, cx| {
            // A running change would skip this one, and the settings must not go without it.
            if ws.extensions.addons.change != super::Change::Idle {
                ws.set_error(tr!("extensions.shared.another_extension_change_is_running"));
                cx.notify();
                return;
            }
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
