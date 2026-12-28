//! MCP servers on the Settings → Extensions page: one On/Off choice per server, off by default.

use creso_extensions::addons::mcp_servers::McpServerContribution;
use creso_kit::component::ActiveTheme;
use creso_kit::{
    Context, Div, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement,
    Styled, div,
};

use super::view::row;
use super::{ExtensionEntry, ExtensionSettingsEditor};

impl ExtensionSettingsEditor {
    pub(super) fn render_mcp_server(
        &self,
        entry: &ExtensionEntry,
        server: &McpServerContribution,
        cx: &Context<'_, Self>,
    ) -> Div {
        let theme = cx.theme();
        let enabled = self.stored.mcp_enabled(&entry.id, &server.id);
        let id = format!("ext-mcp-{}-{}", entry.id, server.id);
        let mut control = div().flex().flex_row().items_center().gap_1();
        for (value, label) in [
            (true, tr!("extensions.shared.on")),
            (false, tr!("extensions.shared.off")),
        ] {
            control = control.child(Self::mcp_pill(
                format!("{id}-{label}"),
                label,
                enabled == value,
                (entry.id.clone(), server.id.clone(), value),
                cx,
            ));
        }
        div()
            .flex()
            .flex_col()
            .gap_1()
            .px_2p5()
            .py_1p5()
            .rounded_md()
            .bg(theme.sidebar)
            .child(row(
                tr!("extensions.mcp.mcp_server", server = server.name),
                tr!(
                    "extensions.mcp.new_agent_chats_get_its_tools",
                    description = server.description
                ),
                control,
                cx,
            ))
    }

    fn mcp_pill(
        id: String,
        label: &'static str,
        active: bool,
        (extension, server, enabled): (String, String, bool),
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let (surface, text, hover) = if active {
            (theme.primary, theme.primary_foreground, theme.primary)
        } else {
            (
                theme.secondary,
                theme.secondary_foreground,
                theme.secondary_hover,
            )
        };
        div()
            .id(id)
            .px_2p5()
            .py_1()
            .rounded_sm()
            .cursor_pointer()
            .text_xs()
            .bg(surface)
            .text_color(text)
            .hover(move |style| style.bg(hover))
            .child(label)
            .on_click(cx.listener(move |editor, _, _, cx| {
                editor.set_mcp_enabled(&extension, &server, enabled, cx);
            }))
    }

    /// Turns a server on or off in the config. The workspace prepares the servers for new chat
    /// sessions when the config is saved.
    fn set_mcp_enabled(
        &mut self,
        extension: &str,
        server: &str,
        enabled: bool,
        cx: &mut Context<'_, Self>,
    ) {
        let updated = self.workspace.update(cx, |ws, cx| {
            let stored = &mut ws.config.extension_settings;
            if stored.mcp_enabled(extension, server) != enabled {
                stored.set_mcp_enabled(extension, server, enabled);
                ws.persist_config_async(cx);
            }
            ws.config.extension_settings.clone()
        });
        if let Ok(stored) = updated {
            self.stored = stored;
        }
        cx.notify();
    }
}
