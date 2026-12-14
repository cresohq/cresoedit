//! Settings → Editor → Extension language tools.

use super::section::SettingsSection;
use crate::workspace::CresoWorkspace;
use gpui_kit::Context;

/// The switch for problems, hover text and quick fixes from extensions.
pub(super) fn add_rows(
    ws: &CresoWorkspace,
    text: &mut SettingsSection<'_>,
    cx: &Context<'_, CresoWorkspace>,
) {
    text.row(
            "Extension language tools",
            &[
                "extension",
                "language",
                "lint",
                "linter",
                "problems",
                "diagnostics",
                "spell",
                "quick fix",
                "hover",
            ],
            |label| {
                let enabled = ws.config.extension_language_tools;
                ws.render_setting_row(
                    label,
                    "Let installed extensions check open files and show problems, hover text, and quick fixes",
                    CresoWorkspace::render_pill_choice(
                        "settings-extension-language-tools",
                        if enabled { "On" } else { "Off" },
                        enabled,
                        cx,
                        |this, _, cx| crate::language_tools::toggle_setting(this, cx),
                    ),
                    cx,
                )
            },
        );
}
