//! The switches in Settings → Agents → Automation for agents that go on without the editor.

use creso_kit::component::switch::Switch;
use creso_kit::{Context, Div};

use crate::workspace::CresoWorkspace;

/// Label and search keywords of the row for the notification.
pub(super) const NOTIFY: (creso_i18n::Key, &[&str]) = (
    tr_key!("settings.shared.notify_when_an_agent_asks"),
    &["notification", "question", "permission", "closed", "alert"],
);

/// Label and search keywords of the row for the question when quitting.
pub(super) const QUIT: (creso_i18n::Key, &[&str]) = (
    tr_key!("settings.shared.ask_before_quitting_with_agents"),
    &["quit", "close", "exit", "background", "stop"],
);

pub(super) fn render_notify_row(
    workspace: &CresoWorkspace,
    label: &'static str,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    workspace.render_switch_row(
        label,
        tr!("settings.agents_alone.notify_explained"),
        Switch::new("settings-notify-agent-questions")
            .checked(workspace.config.notify_agent_questions),
        cx,
        |this, enabled, cx| {
            if this.config.notify_agent_questions == enabled {
                return;
            }
            this.config.notify_agent_questions = enabled;
            this.persist_switch(
                enabled,
                tr!("settings.agents_alone.notify_on"),
                tr!("settings.agents_alone.notify_off"),
                cx,
            );
        },
    )
}

pub(super) fn render_quit_row(
    workspace: &CresoWorkspace,
    label: &'static str,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    workspace.render_switch_row(
        label,
        tr!("settings.agents_alone.quit_explained"),
        Switch::new("settings-confirm-quit-with-agents")
            .checked(workspace.config.confirm_quit_with_agents),
        cx,
        |this, enabled, cx| {
            if this.config.confirm_quit_with_agents == enabled {
                return;
            }
            this.config.confirm_quit_with_agents = enabled;
            this.persist_switch(
                enabled,
                tr!("settings.agents_alone.quit_on"),
                tr!("settings.agents_alone.quit_off"),
                cx,
            );
        },
    )
}
