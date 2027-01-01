//! Settings → Extensions: the list or the details of one extension, and the check for updates.

use creso_kit::component::ActiveTheme;
use creso_kit::{Context, Div};

use super::SettingsModalState;
use super::section::{SettingsSection, settings_page, settings_query_matches};
use crate::workspace::{CresoWorkspace, extension_pages};

const KEYWORDS: &[&str] = &["extension", "extensions", "plugin", "add-on", "mcp server"];

/// Settings → Extensions page (a free function so `CresoWorkspace` gains no `impl` file).
pub(super) fn render_settings_extensions(
    ws: &CresoWorkspace,
    settings: &SettingsModalState,
    query: &str,
    cx: &Context<'_, CresoWorkspace>,
) -> Option<Div> {
    let pages = &settings.extensions;
    if query.is_empty()
        && let Some(details) = extension_pages::render_details(ws, pages, cx)
    {
        return Some(details);
    }
    // A search for the page itself shows all of it, one for an extension only that extension.
    let filter = if settings_query_matches(query, KEYWORDS) {
        ""
    } else {
        query
    };
    let list = extension_pages::render_extensions(ws, pages, filter, cx);
    let mut updates = SettingsSection::new(
        tr_key!("settings.shared.updates"),
        query,
        &["extension", "update"],
    );
    updates.row(
        tr_key!("settings.shared.check_extensions_for_updates"),
        &["auto check", "automatic updates", "update all", "catalog"],
        |label| {
            ws.render_toggle_row(
                label,
                tr!("settings.extensions.look_for_newer_extension_versions_once"),
                "settings-auto-check-extension-updates",
                ws.config.auto_check_extension_updates,
                cx,
                |ws, _, cx| ws.toggle_auto_check_extension_updates(cx),
            )
        },
    );
    settings_page([list, updates.finish(cx.theme().muted_foreground)])
}
