//! The `···` menu of an installed extension.

use std::path::PathBuf;

use creso_extensions::addons::InstalledAddon;
use creso_kit::component::Disableable;
use creso_kit::component::Sizable;
use creso_kit::component::button::{Button, ButtonVariants};
use creso_kit::component::menu::{DropdownMenu, PopupMenuItem};
use creso_kit::{Context, IntoElement};

use super::remove;
use crate::workspace::CresoWorkspace;

/// What the menu offers for one extension.
#[derive(Debug, Clone)]
struct MenuModel {
    id: String,
    name: String,
    enable: bool,
    /// Native code that runs as a process and so has a log.
    native: bool,
    /// Installed from a GitHub release: updates are looked up there.
    from_release: bool,
    development: Option<PathBuf>,
}

pub(super) fn render_addon_manage_menu(
    addon: &InstalledAddon,
    busy: bool,
    cx: &Context<'_, CresoWorkspace>,
) -> impl IntoElement {
    let workspace = cx.weak_entity();
    let model = MenuModel {
        id: addon.manifest.id.clone(),
        name: addon.manifest.name.clone(),
        enable: !addon.enabled,
        native: addon.manifest.kind.is_native(),
        from_release: addon.source.is_some(),
        development: addon.development.clone(),
    };
    Button::new(format!("addon-actions-{}", model.id))
        .xsmall()
        .ghost()
        .label("···")
        .tooltip(tr!("extensions.manage.manage_extension"))
        .disabled(busy)
        .dropdown_menu(move |mut menu, _, _| {
            let item = |label: &'static str,
                        action: fn(
                &mut CresoWorkspace,
                &MenuModel,
                &mut creso_kit::Window,
                &mut Context<'_, CresoWorkspace>,
            )| {
                let workspace = workspace.clone();
                let model = model.clone();
                PopupMenuItem::new(label).on_click(move |_, window, cx| {
                    let _ = workspace.update(cx, |ws, cx| action(ws, &model, window, cx));
                })
            };
            menu = menu.item(item(
                if model.enable {
                    tr!("extensions.manage.enable")
                } else {
                    tr!("extensions.manage.disable")
                },
                |ws, model, window, cx| {
                    let id = model.id.clone();
                    let enable = model.enable;
                    ws.change_addons(window, cx, move |store| store.set_enabled(&id, enable));
                },
            ));
            if model.native {
                menu = menu.item(item(
                    tr!("extensions.manage.show_log"),
                    |ws, model, window, cx| {
                        super::developer::show_log(ws, &model.id, &model.name, window, cx);
                    },
                ));
            }
            if model.from_release {
                menu = menu.item(item(
                    tr!("extensions.manage.check_for_updates"),
                    |ws, model, window, cx| {
                        super::trust::check_release_update(ws, model.id.clone(), window, cx);
                    },
                ));
            }
            menu.item(item(
                tr!("common.remove"),
                |ws, model, window, cx| match &model.development {
                    Some(folder) => super::developer::remove_folder(ws, folder.clone(), window, cx),
                    None => remove::remove(ws, model.id.clone(), window, cx),
                },
            ))
        })
}
