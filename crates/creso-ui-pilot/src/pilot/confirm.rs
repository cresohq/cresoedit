//! The question cards the Pilot and Routines lay over their own view.

use creso_ui_shared::view_helpers::{hint_row, muted};
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::button::Button;
use gpui_kit::{
    AnyElement, App, Div, InteractiveElement, IntoElement, ParentElement, SharedString, Styled, div,
};

/// Lays `card` in the middle of the view and dims the rest with `opacity`.
pub(crate) fn backdrop(id: &'static str, opacity: f32, card: Div, cx: &App) -> AnyElement {
    div()
        .id(id)
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .bg(cx.theme().background.opacity(opacity))
        .occlude()
        .child(card)
        .into_any_element()
}

/// Fills `card` with a warning, its explanation, and the two buttons.
pub(crate) fn question(
    card: Div,
    title: &'static str,
    text: impl Into<SharedString>,
    note: Option<&'static str>,
    [cancel, confirm]: [Button; 2],
    cx: &App,
) -> Div {
    card.p_4()
        .gap_2()
        .shadow_lg()
        .child(hint_row(LucideIcon::TriangleAlert, title, cx))
        .child(div().text_sm().child(text.into()))
        .children(note.map(|note| muted(note, cx)))
        .child(
            div()
                .flex()
                .flex_row()
                .justify_end()
                .gap_1()
                .child(cancel)
                .child(confirm),
        )
}
