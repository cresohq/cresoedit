//! Settings → Extensions: values of the settings that enabled extensions declare.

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
    settings_page([section.finish(muted)])
}
