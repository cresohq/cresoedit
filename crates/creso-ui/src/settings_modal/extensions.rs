//! Settings → Extensions: update checks and the settings that enabled extensions declare.

use gpui_kit::component::ActiveTheme;
use gpui_kit::{Context, Div, div};

use super::SettingsModalState;
use super::section::{SettingsSection, settings_page};
use crate::workspace::CresoWorkspace;

const KEYWORDS: &[&str] = &[
    "extension",
    "extensions",
    "plugin",
    "token",
    "api key",
    "secret",
    "mcp",
    "mcp server",
    "agent tools",
];

/// Settings → Extensions page (a free function so `CresoWorkspace` gains no `impl` file).
pub(super) fn render_settings_extensions(
    ws: &CresoWorkspace,
    settings: &SettingsModalState,
    query: &str,
    cx: &Context<'_, CresoWorkspace>,
) -> Option<Div> {
    let muted = cx.theme().muted_foreground;
    let mut section = SettingsSection::new("Extension settings", query, KEYWORDS);
    match &settings.extensions {
        Some(editor) if section.query().is_empty() => section.child(editor.clone()),
        _ => section.row("Extension settings", KEYWORDS, |label| {
            ws.render_setting_row(
                label,
                "Settings, secrets and MCP servers that installed extensions declare",
                div(),
                cx,
            )
        }),
    }
    let mut updates = SettingsSection::new("Updates", query, &["extension", "update"]);
    updates.row(
        "Check extensions for updates automatically",
        &["auto check", "automatic updates", "update all", "catalog"],
        |label| {
            ws.render_setting_row(
                label,
                "Look for newer extension versions once on each start and show a toast",
                CresoWorkspace::render_switch(
                    "settings-auto-check-extension-updates",
                    label,
                    ws.config.auto_check_extension_updates,
                    cx,
                    |ws, _, cx| ws.toggle_auto_check_extension_updates(cx),
                ),
                cx,
            )
        },
    );
    settings_page([updates.finish(muted), section.finish(muted)])
}
