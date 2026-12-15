//! Extension status items in the status bar's context menu, hidden per project.
//!
//! Every status view whose conditions hold in the open project gets a checked entry. Hiding one
//! is remembered for that project folder only (`extension_status_hidden` in the config); a
//! hidden item is not visible, so its extension does no work for it.

use gpui_kit::{Action, Context};

use super::model::ViewKey;
use crate::workspace::CresoWorkspace;

/// Shows or hides an extension's status item in the open project.
#[derive(Action, Clone, PartialEq, Eq)]
#[action(namespace = creso, no_json)]
pub(crate) struct ToggleExtensionStatusItem {
    pub(crate) key: ViewKey,
}

/// A menu entry: title, whether the item is shown, and what to toggle.
pub(crate) struct StatusMenuEntry {
    pub(crate) title: String,
    pub(crate) shown: bool,
    pub(crate) action: ToggleExtensionStatusItem,
}

/// The config key of a status item.
pub(super) fn item_key(key: &ViewKey) -> String {
    format!("{}/{}", key.extension, key.view)
}

/// Whether the user hid `key` in the open project.
pub(super) fn hidden_here(ws: &CresoWorkspace, key: &ViewKey) -> bool {
    ws.explorer.root_path().is_some_and(|root| {
        ws.config
            .extension_status_hidden(&root.to_string_lossy(), &item_key(key))
    })
}

/// Entries for the status items shown in the open project and the ones the user hid there.
/// An item its extension hides itself (for example outside a GitHub project) is not listed.
pub(crate) fn status_menu_entries(ws: &CresoWorkspace) -> Vec<StatusMenuEntry> {
    if ws.explorer.root_path().is_none() {
        return Vec::new();
    }
    let context = super::window_context(ws);
    let views = &ws.extensions.views;
    views
        .status_specs(&context)
        .into_iter()
        .filter_map(|(key, title)| {
            let hidden = hidden_here(ws, &key);
            let shown = views.status_items().iter().any(|item| item.key == key);
            (hidden || shown).then_some(StatusMenuEntry {
                title,
                shown: !hidden,
                action: ToggleExtensionStatusItem { key },
            })
        })
        .collect()
}

/// Flips whether `key` is hidden in the open project and remembers it.
pub(crate) fn toggle_extension_status_item(
    ws: &mut CresoWorkspace,
    action: &ToggleExtensionStatusItem,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let Some(root) = ws
        .explorer
        .root_path()
        .map(|root| root.to_string_lossy().into_owned())
    else {
        return;
    };
    let item = item_key(&action.key);
    let hidden = ws.config.extension_status_hidden(&root, &item);
    ws.config.set_extension_status_hidden(&root, &item, !hidden);
    ws.persist_config_async(cx);
    super::sync_extension_views(ws, cx);
    cx.notify();
}

/// Status items the user hid in the open project (`extension/view`).
pub(super) struct Hidden(pub(super) std::collections::BTreeSet<String>);

impl Hidden {
    pub(super) fn of(ws: &CresoWorkspace) -> Self {
        Self(
            ws.explorer
                .root_path()
                .and_then(|root| {
                    ws.config
                        .extension_status_hidden
                        .get(root.to_string_lossy().as_ref())
                })
                .cloned()
                .unwrap_or_default(),
        )
    }

    pub(super) fn contains(&self, key: &ViewKey) -> bool {
        !self.0.is_empty() && self.0.contains(&item_key(key))
    }
}
