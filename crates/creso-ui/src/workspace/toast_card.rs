//! The look shared by the workspace's corner toasts: a card with title, detail, × and buttons.

use creso_kit::component::ActiveTheme;
use creso_kit::{
    App, Div, ElementId, FontWeight, InteractiveElement, IntoElement, MouseButton, ParentElement,
    SharedString, Stateful, StatefulInteractiveElement, Styled, div, px, rems,
};

/// Width of every corner toast. Not a share of the parent: the toast stack takes its width from its
/// cards, so a percentage changes between measuring and placing them, and a detail that wraps only
/// in the narrower pass pushes the card into the status bar.
const TOAST_WIDTH_REMS: f32 = 18.4;

/// A toast card; without `close` it cannot be dismissed. The caller positions it (see
/// `render_corner_toasts`).
pub(crate) fn toast_card(
    id: &'static str,
    title: impl IntoElement,
    detail: impl Into<SharedString>,
    close: Option<Stateful<Div>>,
    actions: Vec<Stateful<Div>>,
    cx: &App,
) -> Stateful<Div> {
    let theme = cx.theme();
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
                .child(title),
        )
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(detail.into()),
        );
    let card = div()
        .id(id)
        .occlude()
        .w(rems(TOAST_WIDTH_REMS))
        .flex()
        .flex_col()
        .gap_2()
        .p_3()
        .rounded_lg()
        .border_1()
        .border_color(theme.border)
        .bg(theme.popover)
        .text_color(theme.popover_foreground)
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
                .children(close),
        );
    if actions.is_empty() {
        return card;
    }
    card.child(
        div()
            .flex()
            .flex_row()
            .justify_end()
            .gap_1p5()
            .children(actions),
    )
}

/// The × of a toast.
pub(crate) fn close_button(id: &'static str, cx: &App) -> Stateful<Div> {
    let theme = cx.theme();
    let (fg, hover) = (theme.popover_foreground, theme.secondary_hover);
    div()
        .id(id)
        .px_1()
        .rounded_sm()
        .cursor_pointer()
        .text_xs()
        .text_color(theme.muted_foreground)
        .hover(move |s| s.bg(hover).text_color(fg))
        .child("×")
}

/// A button of a toast; `primary` for the one it is about.
pub(crate) fn action_button(
    id: impl Into<ElementId>,
    label: &'static str,
    primary: bool,
    cx: &App,
) -> Stateful<Div> {
    let theme = cx.theme();
    let (bg, fg, hover) = if primary {
        (theme.primary, theme.primary_foreground, theme.primary_hover)
    } else {
        (
            theme.secondary,
            theme.secondary_foreground,
            theme.secondary_hover,
        )
    };
    div()
        .id(id)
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
