//! Settings → Agents → Setup changes: whether agent chats may propose changes to CresoEdit's
//! settings and setup for the user to confirm, and whether those may add new MCP servers.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, switch::Switch};
use gpui_kit::{Context, Div, ParentElement as _, Styled as _, div};

use super::section::SettingsSection;
use crate::workspace::CresoWorkspace;

/// Label of the settings row.
const LABEL: creso_i18n::Key = tr_key!("settings.agent_setup.allow_agents_to_propose_changes_to");

/// Label of the MCP servers row.
const MCP_LABEL: creso_i18n::Key =
    tr_key!("settings.agent_setup.allow_agents_to_propose_mcp_servers");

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
    let mut section = SettingsSection::new(
        tr_key!("settings.agent_setup.setup_changes"),
        query,
        KEYWORDS,
    );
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
        .accessibility_label(String::from(LABEL.text()))
        .tooltip(tr!(
            "settings.agent_setup.new_agent_chats_can_propose_settings"
        ))
        .on_change(cx.listener(|ws, enabled, _, cx| set_enabled(ws, *enabled, cx)));
    let docs = Button::new("settings-agent-setup-docs")
        .small()
        .ghost()
        .label(tr!("settings.agent_setup.how_it_works"))
        .on_click(|_, _, cx| cx.open_url(DOCS_URL));
    let description = if ws.config.cresoedit_mcp_server {
        tr!("settings.agent_setup.agents_show_the_changes_in_one")
    } else {
        tr!("settings.agent_setup.needs_the_cresoedit_mcp_server")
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
        .accessibility_label(String::from(MCP_LABEL.text()))
        .tooltip(tr!(
            "settings.agent_setup.proposals_can_add_new_mcp_servers"
        ))
        .on_change(cx.listener(|ws, enabled, _, cx| set_mcp_enabled(ws, *enabled, cx)));
    let description = if ws.config.agent_setup_changes && ws.config.cresoedit_mcp_server {
        tr!("settings.agent_setup.a_new_server_runs_as_a")
    } else {
        tr!("settings.agent_setup.needs_allow_agents_to_propose_changes")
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
        tr!("settings.agent_setup.agents_proposing_mcp_servers_on_new")
    } else {
        tr!("settings.agent_setup.agents_proposing_mcp_servers_off")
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
        tr!("settings.agent_setup.agent_setup_changes_on_new_chats")
    } else {
        tr!("settings.agent_setup.agent_setup_changes_off")
    });
    cx.notify();
}
