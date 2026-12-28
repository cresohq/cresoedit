//! Installing an extension from this computer: a package file or an unpacked folder.

use std::path::PathBuf;

use creso_kit::{Context, Window};

use super::trust;
use crate::path_picker::{pick_file, pick_folder};
use crate::workspace::CresoWorkspace;

/// Asks for an extension package and installs it; `trusted_native` for one with executable code.
pub(in crate::workspace::extensions) fn import_addon(
    window: &Window,
    cx: &Context<'_, CresoWorkspace>,
    trusted_native: bool,
) {
    let picked = pick_file(
        if trusted_native {
            tr!("extensions.extensions.install_trusted_executable_zip_runs")
        } else {
            tr!("extensions.extensions.install_cresoedit_add_on_zip")
        },
        cx,
    );
    cx.spawn_in(window, async move |this, cx| {
        let picked = picked.await;
        let _ = this.update_in(cx, |ws, window, cx| {
            let Some(path) = picked_path(ws, picked, cx) else {
                return;
            };
            if trusted_native {
                trust::prepare_trusted_install(
                    ws,
                    window,
                    cx,
                    tr!("extensions.extensions.reading_the_extension"),
                    trust::TrustAction::Install,
                    move |store| store.prepare_local(&path).map(Some),
                );
            } else {
                ws.change_addons(window, cx, move |store| store.install_local(&path));
            }
        });
    })
    .detach();
}

/// Asks for an unpacked extension folder and loads it as a development extension.
pub(in crate::workspace::extensions) fn load_extension_folder(
    window: &Window,
    cx: &Context<'_, CresoWorkspace>,
) {
    let picked = pick_folder(
        tr!("extensions.developer.load_extension_folder_runs_its_dev"),
        cx,
    );
    cx.spawn_in(window, async move |this, cx| {
        let picked = picked.await;
        let _ = this.update_in(cx, |ws, window, cx| {
            if let Some(folder) = picked_path(ws, picked, cx) {
                ws.change_addons(window, cx, move |store| {
                    store.add_development_folder(&folder).map(drop)
                });
            }
        });
    })
    .detach();
}

/// The chosen path, after showing why the dialog could not ask for one.
fn picked_path(
    ws: &mut CresoWorkspace,
    picked: Result<Option<PathBuf>, String>,
    cx: &mut Context<'_, CresoWorkspace>,
) -> Option<PathBuf> {
    picked.unwrap_or_else(|error| {
        ws.extensions.addons.local_error = Some(error);
        cx.notify();
        None
    })
}
