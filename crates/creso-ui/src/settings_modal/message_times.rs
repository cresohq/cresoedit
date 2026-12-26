//! The "Message times" switch in Settings → Agents → Chat.

use gpui_kit::component::{Sizable, switch::Switch};
use gpui_kit::{Context, Div};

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
    let switch = Switch::new("settings-agent-message-times")
        .small()
        .checked(workspace.config.agent_message_times)
        .accessibility_label(String::from(LABEL.text()))
        .tooltip(tr!("settings.message_times.show_the_time_each_message_was"))
        .on_change(cx.listener(|this, enabled, _, cx| {
            set_message_times(this, *enabled, cx);
        }));
    workspace.render_setting_row(
        label,
        tr!("settings.message_times.show_when_each_chat_message_was"),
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
        tr!("settings.message_times.message_times_on")
    } else {
        tr!("settings.message_times.message_times_off")
    });
    cx.notify();
}
