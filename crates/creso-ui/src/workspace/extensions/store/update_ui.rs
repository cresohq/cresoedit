//! The start toast for extension updates and the **Update all** button of the Extensions sidebar.

use gpui_kit::component::button::Button;
use gpui_kit::component::{ActiveTheme, Disableable, Sizable};
use gpui_kit::{
    Context, Div, FontWeight, Hsla, InteractiveElement, IntoElement, MouseButton, ParentElement,
    StatefulInteractiveElement, Styled, Window, div, px, relative, rems,
};

use super::{Change, CresoWorkspace, recovery, update_all};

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
    let releases: Vec<_> = state.announced_updates().into_iter().cloned().collect();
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
    let theme = cx.theme();
    let (fg, muted, hover) = (
        theme.popover_foreground,
        theme.muted_foreground,
        theme.secondary_hover,
    );
    let text = div()
        .flex()
        .flex_col()
        .gap_0p5()
        .flex_1()
        .min_w(px(0.0))
        .child(
            div()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .child(toast.title()),
        )
        .child(div().text_xs().text_color(muted).child(toast.detail()));
    let close = div()
        .id("extension-update-toast-dismiss")
        .px_1()
        .rounded_sm()
        .cursor_pointer()
        .text_xs()
        .text_color(muted)
        .hover(move |s| s.bg(hover).text_color(fg))
        .on_click(cx.listener(|ws, _, window, cx| {
            cx.stop_propagation();
            run(ws, ToastAction::Later, window, cx);
        }))
        .child("×");
    let mut actions = div().flex().flex_row().justify_end().gap_1p5();
    for (index, (label, action)) in [
        ("Later", ToastAction::Later),
        ("Show", ToastAction::Show),
        ("Update all", ToastAction::UpdateAll),
    ]
    .into_iter()
    .enumerate()
    {
        let colors = if action == ToastAction::UpdateAll {
            (theme.primary, theme.primary_foreground, theme.primary_hover)
        } else {
            (theme.secondary, theme.secondary_foreground, hover)
        };
        actions = actions.child(toast_button(index, label, colors).on_click(cx.listener(
            move |ws, _, window, cx| {
                cx.stop_propagation();
                run(ws, action, window, cx);
            },
        )));
    }
    Some(
        div()
            .id("extension-update-toast")
            .occlude()
            .w(rems(20.0))
            .max_w(relative(0.92))
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .rounded_lg()
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .text_color(fg)
            .shadow_lg()
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_start()
                    .justify_between()
                    .gap_2()
                    .child(text)
                    .child(close),
            )
            .child(actions),
    )
}

/// **Update all (N)** for the Extensions header while the loaded catalog offers updates.
pub(in crate::workspace::extensions) fn render_update_all_button(
    ws: &CresoWorkspace,
    cx: &Context<'_, CresoWorkspace>,
) -> Option<Button> {
    let state = &ws.extensions.addons;
    let count = state.available_updates().len();
    if count == 0 {
        return None;
    }
    let busy = state.change != Change::Idle || state.batch.has_pending_work();
    Some(
        Button::new("extensions-update-all")
            .small()
            .label(format!("Update all ({count})"))
            .disabled(busy)
            .on_click(cx.listener(|ws, _, window, cx| {
                let releases = ws
                    .extensions
                    .addons
                    .available_updates()
                    .into_iter()
                    .cloned()
                    .collect();
                recovery::confirm_updates(ws, releases, window, cx);
            })),
    )
}

fn toast_button(
    index: usize,
    label: &'static str,
    (bg, fg, hover): (Hsla, Hsla, Hsla),
) -> gpui_kit::Stateful<Div> {
    div()
        .id(("extension-update-toast-action", index))
        .px_2p5()
        .py_1()
        .rounded_sm()
        .cursor_pointer()
        .text_xs()
        .bg(bg)
        .text_color(fg)
        .hover(move |s| s.bg(hover))
        .child(label)
}
