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
    let mut section = SettingsSection::new(
        tr_key!("settings.extensions.extension_settings"),
        query,
        KEYWORDS,
    );
    match &settings.extensions {
        Some(editor) if section.query().is_empty() => section.child(editor.clone()),
        _ => section.row(
            tr_key!("settings.extensions.extension_settings"),
            KEYWORDS,
            |label| {
                ws.render_setting_row(
                    label,
                    tr!("settings.extensions.settings_secrets_and_mcp_servers_that"),
                    div(),
                    cx,
                )
            },
        ),
    }
    let mut updates = SettingsSection::new(
        tr_key!("settings.shared.updates"),
        query,
        &["extension", "update"],
    );
    updates.row(
        tr_key!("settings.shared.check_extensions_for_updates"),
        &["auto check", "automatic updates", "update all", "catalog"],
        |label| {
            ws.render_setting_row(
                label,
                tr!("settings.extensions.look_for_newer_extension_versions_once"),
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
