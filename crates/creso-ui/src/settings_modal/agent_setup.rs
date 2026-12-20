//! Settings → Agents → Setup changes: whether agent chats may propose changes to CresoEdit's
//! settings and setup for the user to confirm, and whether those may add new MCP servers.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, switch::Switch};
use gpui_kit::{Context, Div, ParentElement as _, Styled as _, div};

use super::section::SettingsSection;
use crate::workspace::CresoWorkspace;

/// Label of the settings row.
const LABEL: &str = "Allow agents to propose changes to CresoEdit";

/// Label of the MCP servers row.
const MCP_LABEL: &str = "Allow agents to propose MCP servers";

const KEYWORDS: &[&str] = &[
    "setup",
    "set up",
    "propose",
    "configure",
    "agent",
    "mcp",
    "confirm",
    "settings",
];

/// The user docs section about the feature.
const DOCS_URL: &str = "https://github.com/cresohq/cresoedit/blob/main/docs/user/agents.md#setting-up-cresoedit-from-a-chat";

pub(super) fn render_section(
    ws: &CresoWorkspace,
    query: &str,
    cx: &Context<'_, CresoWorkspace>,
) -> Option<Div> {
    let mut section = SettingsSection::new("Setup changes", query, KEYWORDS);
    section.row(LABEL, &[], |label| render_row(ws, label, cx));
    section.row(MCP_LABEL, &["mcp server", "server"], |label| {
        render_mcp_row(ws, label, cx)
    });
    section.finish(cx.theme().muted_foreground)
}

fn render_row(ws: &CresoWorkspace, label: &'static str, cx: &Context<'_, CresoWorkspace>) -> Div {
    let switch = Switch::new("settings-agent-setup-changes")
        .small()
        .checked(ws.config.agent_setup_changes)
        .accessibility_label(String::from(LABEL))
        .tooltip(
            "New agent chats can propose settings, shortcuts, extensions, snippets, tasks, \
             routines, and Pilot changes. Nothing changes until you apply them in a dialog.",
        )
        .on_change(cx.listener(|ws, enabled, _, cx| set_enabled(ws, *enabled, cx)));
    let docs = Button::new("settings-agent-setup-docs")
        .small()
        .ghost()
        .label("How it works ↗")
        .on_click(|_, _, cx| cx.open_url(DOCS_URL));
    let description = if ws.config.cresoedit_mcp_server {
        "Agents show the changes in one dialog; you pick which ones to apply (off by default)"
    } else {
        "Needs the CresoEdit MCP server (Settings → MCP Servers), which is off"
    };
    ws.render_setting_row(
        label,
        description,
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(docs)
            .child(switch),
        cx,
    )
}

fn render_mcp_row(
    ws: &CresoWorkspace,
    label: &'static str,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    let switch = Switch::new("settings-agent-setup-mcp-servers")
        .small()
        .checked(ws.config.agent_setup_mcp_servers)
        .accessibility_label(String::from(MCP_LABEL))
        .tooltip(
            "Proposals can add new MCP servers. Each one shows its full command and is \
             unchecked in the dialog. Agents never change existing servers or set secrets.",
        )
        .on_change(cx.listener(|ws, enabled, _, cx| set_mcp_enabled(ws, *enabled, cx)));
    let description = if ws.config.agent_setup_changes && ws.config.cresoedit_mcp_server {
        "A new server runs as a program with your permissions in new chats (off by default)"
    } else {
        "Needs “Allow agents to propose changes to CresoEdit”, which is off"
    };
    ws.render_setting_row(label, description, switch, cx)
}

fn set_mcp_enabled(ws: &mut CresoWorkspace, enabled: bool, cx: &mut Context<'_, CresoWorkspace>) {
    if ws.config.agent_setup_mcp_servers == enabled {
        return;
    }
    ws.config.agent_setup_mcp_servers = enabled;
    ws.persist_config_async(cx);
    ws.set_info(if enabled {
        "Agents proposing MCP servers: On (new chats)"
    } else {
        "Agents proposing MCP servers: Off"
    });
    cx.notify();
}

fn set_enabled(ws: &mut CresoWorkspace, enabled: bool, cx: &mut Context<'_, CresoWorkspace>) {
    if ws.config.agent_setup_changes == enabled {
        return;
    }
    ws.config.agent_setup_changes = enabled;
    ws.persist_config_async(cx);
    ws.set_info(if enabled {
        "Agent setup changes: On (new chats can propose changes)"
    } else {
        "Agent setup changes: Off"
    });
    cx.notify();
}
