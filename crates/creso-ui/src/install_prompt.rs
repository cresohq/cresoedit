//! Pieces shared by the prompts that offer to install a missing tool (formatters, `FFmpeg`).

use creso_kit::component::button::{Button, ButtonVariants as _};
use creso_kit::component::{ActiveTheme as _, Sizable as _};
use creso_kit::{
    App, ClipboardItem, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, px,
};

const OUTPUT_MAX_HEIGHT_PX: f32 = 160.0;

/// The install command in a code box, with a button (`copy_id`) to copy it.
pub(crate) fn command_box(
    copy_id: &'static str,
    command: String,
    cx: &App,
) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let copied = command.clone();
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_2()
        .pl_2()
        .pr_1()
        .py_1()
        .rounded_md()
        .bg(theme.secondary)
        .child(
            div()
                .min_w_0()
                .font_family(theme.mono_font_family.clone())
                .child(command),
        )
        .child(
            Button::new(copy_id)
                .xsmall()
                .ghost()
                .flex_none()
                .label(tr!("common.copy"))
                .on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
                }),
        )
}

/// The end of a failed installer's output, scrolling when it is long.
pub(crate) fn output_box(id: &'static str, output: String, cx: &App) -> impl IntoElement + use<> {
    let theme = cx.theme();
    div()
        .id(id)
        .max_h(px(OUTPUT_MAX_HEIGHT_PX))
        .overflow_y_scroll()
        .p_2()
        .rounded_md()
        .bg(theme.secondary)
        .text_color(theme.danger)
        .font_family(theme.mono_font_family.clone())
        .whitespace_normal()
        .child(output)
}
