//! Extension views of kind `panel`: one entity per opened panel, fed with the newest model.

use creso_kit::{AppContext as _, Context, Entity, Subscription, Window};

use super::model::{self, ViewKey, ViewState};
use super::{ExtensionViews, sync_extension_views};
use crate::extension_panel::{ExtensionPanel, Output};
use crate::workspace::focus_fallback::FocusTarget;
use crate::workspace::{CresoWorkspace, SidebarTab};
use creso_extensions::views::ViewKind;

/// A panel entity and the subscription that carries its output to the workspace.
pub(super) struct OpenPanel {
    pub(super) entity: Entity<ExtensionPanel>,
    _subscription: Subscription,
}

/// Opens the sidebar panel of a tree or panel view.
pub(crate) fn select_extension_view(
    ws: &mut CresoWorkspace,
    key: ViewKey,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    ws.extensions.clear_active_provider();
    if !ws.extensions.views.panels.contains_key(&key) {
        open_panel(ws, &key, window, cx);
    }
    ws.extensions.views.active_tree = Some(key);
    ws.sidebar_tab = SidebarTab::Extension;
    sync_extension_views(ws, cx);
    cx.notify();
}

/// Creates the panel entity of `key` when the view is a panel.
fn open_panel(
    ws: &mut CresoWorkspace,
    key: &ViewKey,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let views = &ws.extensions.views;
    let Some(live) = views.live(&key.extension).cloned() else {
        return;
    };
    if !live
        .views()
        .iter()
        .any(|spec| spec.id == key.view && spec.kind == ViewKind::Panel)
    {
        return;
    }
    let title = views
        .trees
        .iter()
        .find(|button| button.key == *key)
        .map_or_else(|| key.view.clone(), |button| button.title.clone());
    let view = key.view.clone();
    let entity = cx.new(|cx| ExtensionPanel::new(live, view, title, window, cx));
    if let Some(state) = views.models.get(key) {
        let state = model::panel_state(state);
        entity.update(cx, |panel, cx| panel.set_state(state, cx));
    }
    let owner = key.clone();
    let subscription = cx.subscribe_in(
        &entity,
        window,
        move |ws, _, output: &Output, window, cx| match output {
            Output::Message(message) => {
                ws.set_info(message.clone());
                cx.notify();
            }
            Output::Failed(error) => {
                ws.set_error(format!("{}: {error}", owner.extension));
                cx.notify();
            }
            // Refreshing pushes the new model directly to the panel entity; the workspace needs
            // no redraw.
            Output::Refresh => super::refresh_extension_view(ws, &owner, cx),
            Output::Host(action) => {
                super::host_action::run(ws, &owner, action, window, cx);
                cx.notify();
            }
            Output::Dismiss => ws.move_focus(FocusTarget::ActiveEditor, window, cx),
        },
    );
    ws.extensions.views.panels.insert(
        key.clone(),
        OpenPanel {
            entity,
            _subscription: subscription,
        },
    );
}

/// Hands a new render result to the panel entity of `key`, if it is open.
pub(super) fn push_state(
    views: &ExtensionViews,
    key: &ViewKey,
    state: &ViewState,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    if let Some(open) = views.panels.get(key) {
        let state = model::panel_state(state);
        open.entity
            .update(cx, |panel, cx| panel.set_state(state, cx));
    }
}

/// The entity of the open panel view, for the sidebar.
pub(crate) fn active_extension_panel(ws: &CresoWorkspace) -> Option<Entity<ExtensionPanel>> {
    let views = &ws.extensions.views;
    let key = views.active_tree.as_ref()?;
    views.panels.get(key).map(|open| open.entity.clone())
}
