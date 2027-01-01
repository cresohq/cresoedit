//! A small number on or next to an icon, such as how many updates wait.

use creso_kit::component::ActiveTheme;
use creso_kit::{App, Div, ParentElement, Styled, div, px};

/// The number in a small pill.
#[must_use]
pub fn count_badge(count: usize, cx: &App) -> Div {
    div()
        .flex_shrink_0()
        .rounded_full()
        .min_w(px(14.))
        .px(px(3.))
        .bg(cx.theme().primary)
        .text_color(cx.theme().primary_foreground)
        .text_size(px(10.))
        .line_height(px(14.))
        .text_center()
        .child(count.to_string())
}
