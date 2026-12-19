//! The "Message times" switch in Settings → Agents → Chat.

use gpui_kit::component::{Sizable, switch::Switch};
use gpui_kit::{Context, Div};

use crate::workspace::CresoWorkspace;

/// Label of the settings row.
pub(super) const LABEL: &str = "Message times";

/// Search keywords of the settings row.
pub(super) const KEYWORDS: &[&str] = &["time", "timestamp", "clock", "sent", "when", "hour"];

/// The settings row with the switch.
pub(super) fn render_message_times_setting_row(
    workspace: &CresoWorkspace,
    label: &'static str,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    let switch = Switch::new("settings-agent-message-times")
        .small()
        .checked(workspace.config.agent_message_times)
        .accessibility_label(String::from(LABEL))
        .tooltip(
            "Show the time each message was sent next to its author in agent chats. \
             The Remote Companion has its own switch in its menu.",
        )
        .on_change(cx.listener(|this, enabled, _, cx| {
            set_message_times(this, *enabled, cx);
        }));
    workspace.render_setting_row(
        label,
        "Show when each chat message was sent (on by default)",
        switch,
        cx,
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
    workspace.persist_config_async(cx);
    workspace.set_info(if enabled {
        "Message times: On"
    } else {
        "Message times: Off"
    });
    cx.notify();
}
