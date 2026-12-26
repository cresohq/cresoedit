//! The minimap rows of Settings → Editor.

use gpui_kit::component::ActiveTheme;
use gpui_kit::{Context, Div, ParentElement, Styled, div, rems};

use crate::settings_modal::section::SettingsSection;
use crate::workspace::CresoWorkspace;

/// Adds the **Minimap** and **Minimap width** rows to the editor settings.
pub(super) fn add_minimap_rows(
    ws: &CresoWorkspace,
    text: &mut SettingsSection<'_>,
    cx: &Context<'_, CresoWorkspace>,
) {
    text.row(
        tr_key!("settings.shared.minimap"),
        &["overview", "scroll map", "code map"],
        |label| {
            let enabled = ws.config.minimap;
            ws.render_setting_row(
                label,
                tr!("settings.editor.show_a_scaled_down_overview_of"),
                CresoWorkspace::render_switch(
                    "settings-minimap",
                    label,
                    enabled,
                    cx,
                    |this, _, cx| {
                        this.toggle_minimap(cx);
                    },
                ),
                cx,
            )
        },
    );
    text.row(
        tr_key!("settings.shared.minimap_width"),
        &["overview", "minimap size"],
        |label| render_minimap_width_row(ws, label, cx),
    );
}

fn render_minimap_width_row(
    ws: &CresoWorkspace,
    label: &'static str,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    let steps = div()
        .flex()
        .items_center()
        .gap_1()
        .child(CresoWorkspace::render_step_button(
            "settings-minimap-width-dec",
            "−",
            cx,
            |this, _, cx| this.step_minimap_width(false, cx),
        ))
        .child(
            div()
                .w(rems(3.25))
                .flex()
                .justify_center()
                .text_xs()
                .text_color(cx.theme().foreground)
                .child(tr!(
                    "settings.editor.px",
                    minimap_width = format_args!("{:.0}", ws.config.minimap_width)
                )),
        )
        .child(CresoWorkspace::render_step_button(
            "settings-minimap-width-inc",
            "+",
            cx,
            |this, _, cx| this.step_minimap_width(true, cx),
        ));
    ws.render_setting_row(
        label,
        tr!("settings.editor.width_of_the_minimap_in_pixels"),
        steps,
        cx,
    )
}
