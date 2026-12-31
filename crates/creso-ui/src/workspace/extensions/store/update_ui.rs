//! The start toast for extension updates and the **Update all** button of the Extensions sidebar.

use creso_kit::component::button::Button;
use creso_kit::component::{Disableable, Sizable};
use creso_kit::{Context, IntoElement, StatefulInteractiveElement, Window};

use creso_ui_shared::toast_card::{action_button, close_button, toast_card};

use super::{Change, CresoWorkspace, recovery, update_all};
use crate::language_addons::LanguageAddons;

pub(in crate::workspace) const fn update_count(ws: &CresoWorkspace) -> usize {
    ws.extensions.addons.updates.count
}

/// What a toast button does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ToastAction {
    Later,
    Show,
    UpdateAll,
}

/// Opens the start toast in this window when the catalog offers updates that were not dismissed.
pub(super) fn announce(ws: &mut CresoWorkspace, cx: &mut Context<'_, CresoWorkspace>) {
    let state = &ws.extensions.addons;
    let releases: Vec<_> = state
        .announced_updates(cx.global::<LanguageAddons>())
        .into_iter()
        .cloned()
        .collect();
    let key = update_all::key(releases.iter().map(|release| &release.manifest));
    if !update_all::announce(&key, state.updates.dismissed.as_deref(), releases.len()) {
        return;
    }
    ws.extensions.addons.updates.toast = Some(update_all::UpdateToast { releases, key });
    cx.notify();
}

fn run(
    ws: &mut CresoWorkspace,
    action: ToastAction,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let Some(toast) = ws.extensions.addons.updates.toast.take() else {
        return;
    };
    cx.notify();
    match action {
        ToastAction::Later => {
            ws.extensions.addons.updates.dismissed = Some(toast.key.clone());
            cx.background_executor()
                .spawn(async move { update_all::save_dismissed(&toast.key) })
                .detach();
        }
        ToastAction::Show => ws.open_filtered_extensions("", window, cx),
        ToastAction::UpdateAll => recovery::confirm_updates(ws, toast.releases, window, cx),
    }
}

/// The extension update toast, when this window shows one (a free function so
/// `CresoWorkspace` gains no `impl` file).
pub(in crate::workspace) fn render_toast(
    ws: &CresoWorkspace,
    cx: &Context<'_, CresoWorkspace>,
) -> Option<impl IntoElement> {
    let toast = ws.extensions.addons.updates.toast.as_ref()?;
    let close = close_button("extension-update-toast-dismiss", cx).on_click(cx.listener(
        |ws, _, window, cx| {
            cx.stop_propagation();
            run(ws, ToastAction::Later, window, cx);
        },
    ));
    let actions = [
        (tr!("common.later"), ToastAction::Later),
        (tr!("extensions.update_ui.show"), ToastAction::Show),
        (tr!("extensions.shared.update_all"), ToastAction::UpdateAll),
    ]
    .into_iter()
    .enumerate()
    .map(|(index, (label, action))| {
        let primary = action == ToastAction::UpdateAll;
        action_button(("extension-update-toast-action", index), label, primary, cx).on_click(
            cx.listener(move |ws, _, window, cx| {
                cx.stop_propagation();
                run(ws, action, window, cx);
            }),
        )
    })
    .collect();
    Some(toast_card(
        "extension-update-toast",
        toast.title(),
        toast.detail(),
        Some(close),
        actions,
        cx,
    ))
}

/// **Update all (N)** for the Extensions header while the loaded catalog offers updates.
pub(in crate::workspace::extensions) fn render_update_all_button(
    ws: &CresoWorkspace,
    cx: &Context<'_, CresoWorkspace>,
) -> Option<Button> {
    let state = &ws.extensions.addons;
    let count = update_count(ws);
    if count == 0 {
        return None;
    }
    let busy = state.change != Change::Idle || state.batch.has_pending_work();
    Some(
        Button::new("extensions-update-all")
            .small()
            .label(tr!("extensions.update_ui.update_all", count))
            .disabled(busy)
            .on_click(cx.listener(|ws, _, window, cx| {
                let releases = ws
                    .extensions
                    .addons
                    .available_updates(cx.global::<LanguageAddons>())
                    .into_iter()
                    .cloned()
                    .collect();
                recovery::confirm_updates(ws, releases, window, cx);
            })),
    )
}
