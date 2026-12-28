//! The minimap rows of Settings → Editor.

use creso_kit::{Context, Div};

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
            ws.render_toggle_row(
                label,
                tr!("settings.editor.show_a_scaled_down_overview_of"),
                "settings-minimap",
                enabled,
                cx,
                |this, _, cx| {
                    this.toggle_minimap(cx);
                },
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
    let steps = CresoWorkspace::render_stepper(
        ("settings-minimap-width-dec", "settings-minimap-width-inc"),
        3.25,
        tr!(
            "settings.editor.px",
            minimap_width = format_args!("{:.0}", ws.config.minimap_width)
        ),
        cx,
        |ws, up, _, cx| ws.step_minimap_width(up, cx),
    );
    ws.render_setting_row(
        label,
        tr!("settings.editor.width_of_the_minimap_in_pixels"),
        steps,
        cx,
    )
}
