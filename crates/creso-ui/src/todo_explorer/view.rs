//! TODO Explorer rows in the Quick Open list.

use creso_projects::MarkerHit;
use gpui_kit::component::ActiveTheme;
use gpui_kit::{
    Context, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    div, relative,
};

use crate::workspace::CresoWorkspace;

/// A marker row: the marker, its message, and `path:line`. A click opens the line.
pub(crate) fn marker_row(
    index: usize,
    hit: &MarkerHit,
    is_selected: bool,
    cx: &Context<'_, CresoWorkspace>,
) -> impl IntoElement {
    let theme = cx.theme();
    let selected_surface = theme.sidebar_accent;
    let accent = theme.warning;
    let muted = theme.muted_foreground;
    let location = format!("{}:{}", hit.relative_path, hit.line_number);
    let message = if hit.message.is_empty() {
        div()
            .text_sm()
            .text_color(muted)
            .child(tr!("app.todo_explorer.no_description"))
    } else {
        div().text_sm().truncate().child(hit.message.clone())
    };
    let target = hit.clone();

    div()
        .id(("quick-open-marker-row", index))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_2()
        .px_3()
        .py_1p5()
        .rounded_md()
        .cursor_pointer()
        .bg(if is_selected {
            selected_surface
        } else {
            theme.popover
        })
        .text_color(if is_selected {
            theme.sidebar_accent_foreground
        } else {
            theme.popover_foreground
        })
        .hover(move |row| row.bg(selected_surface))
        .on_click(cx.listener(move |this, _, window, cx| {
            this.dismiss_modal(window, cx);
            super::open_marker(this, target.clone(), window, cx);
        }))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .min_w_0()
                .child(
                    div()
                        .flex_shrink_0()
                        .px_1()
                        .rounded_sm()
                        .bg(accent.opacity(0.15))
                        .text_xs()
                        .text_color(accent)
                        .child(hit.marker.to_string()),
                )
                .child(message),
        )
        .child(
            div()
                .flex_shrink_0()
                .max_w(relative(0.5))
                .truncate()
                .text_xs()
                .text_color(muted)
                .child(location),
        )
}

/// A muted note line in the Quick Open list (empty states and footers).
pub(crate) fn note_row(note: String, cx: &Context<'_, CresoWorkspace>) -> impl IntoElement {
    div()
        .px_3()
        .py_2()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(note)
}
