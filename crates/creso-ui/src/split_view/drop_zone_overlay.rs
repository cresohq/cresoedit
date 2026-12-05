//! Drop-target highlight for dragging tabs and files onto a pane.

use creso_core::DropZone;
use gpui_kit::component::ActiveTheme;
use gpui_kit::{App, Div, ParentElement, Styled, div, relative};

/// The highlight drawn over a pane while a tab or file is dragged onto `zone`.
pub(super) fn render_drop_zone_overlay(zone: DropZone, cx: &App) -> Div {
    let theme = cx.theme();
    let accent = theme.primary;
    let fill = accent.opacity(0.18);
    let label = match zone {
        DropZone::Center => "Open here",
        DropZone::Left => "Split left",
        DropZone::Right => "Split right",
        DropZone::Top => "Split above",
        DropZone::Bottom => "Split below",
    };

    let mut overlay = div()
        .absolute()
        .flex()
        .items_center()
        .justify_center()
        .bg(fill)
        .border_2()
        .border_color(accent)
        .rounded_md()
        .child(
            div()
                .px_3()
                .py_1()
                .rounded_md()
                .bg(theme.popover)
                .text_xs()
                .text_color(theme.popover_foreground)
                .child(label),
        );

    overlay = match zone {
        DropZone::Center => overlay.inset_1(),
        DropZone::Left => overlay.top_1().bottom_1().left_1().w(relative(0.49)),
        DropZone::Right => overlay.top_1().bottom_1().right_1().w(relative(0.49)),
        DropZone::Top => overlay.top_1().left_1().right_1().h(relative(0.49)),
        DropZone::Bottom => overlay.bottom_1().left_1().right_1().h(relative(0.49)),
    };

    overlay
}
