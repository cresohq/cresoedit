//! The "Message times" switch in Settings → Agents → Chat.

use creso_kit::component::switch::Switch;
use creso_kit::{Context, Div};

use crate::workspace::CresoWorkspace;

/// Label of the settings row.
pub(super) const LABEL: creso_i18n::Key = tr_key!("settings.shared.message_times");

/// Search keywords of the settings row.
pub(super) const KEYWORDS: &[&str] = &["time", "timestamp", "clock", "sent", "when", "hour"];

/// The settings row with the switch.
pub(super) fn render_message_times_setting_row(
    workspace: &CresoWorkspace,
    label: &'static str,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    workspace.render_switch_row(
        label,
        tr!("settings.message_times.show_when_each_chat_message_was"),
        Switch::new("settings-agent-message-times")
            .checked(workspace.config.agent_message_times)
            .tooltip(tr!("settings.message_times.show_the_time_each_message_was")),
        cx,
        |this, enabled, cx| {
            set_message_times(this, enabled, cx);
        },
    )
}

fn set_message_times(
    workspace: &mut CresoWorkspace,
    enabled: bool,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    if workspace.config.agent_message_times == enabled {
        return;
    }
    workspace.config.agent_message_times = enabled;
    workspace.persist_switch(
        enabled,
        tr!("settings.message_times.message_times_on"),
        tr!("settings.message_times.message_times_off"),
        cx,
    );
}
