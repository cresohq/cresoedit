//! The "Tips in new chats" switch in Settings → Agents → Chat.

use gpui_kit::component::{Sizable, switch::Switch};
use gpui_kit::{Context, Div};

use crate::workspace::CresoWorkspace;

/// Label of the settings row.
pub(super) const LABEL: &str = "Tips in new chats";

/// Search keywords of the settings row.
pub(super) const KEYWORDS: &[&str] = &["tip", "hint", "suggestion", "example", "prompt", "try"];

/// The settings row with the switch.
pub(super) fn render_chat_tips_setting_row(
    workspace: &CresoWorkspace,
    label: &'static str,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    let switch = Switch::new("settings-agent-chat-tips")
        .small()
        .checked(workspace.config.agent_chat_tips)
        .accessibility_label(String::from(LABEL))
        .tooltip("Each tip is a prompt to try, such as creating a theme, and shows only once.")
        .on_change(cx.listener(|this, enabled, _, cx| set_chat_tips(this, *enabled, cx)));
    workspace.render_setting_row(
        label,
        "Show at most one tip a day above the message box of a new chat (on by default)",
        switch,
        cx,
    )
}

/// Turns tips in new chats on or off and saves it.
pub(crate) fn set_chat_tips(
    workspace: &mut CresoWorkspace,
    enabled: bool,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    if workspace.config.agent_chat_tips == enabled {
        return;
    }
    workspace.config.agent_chat_tips = enabled;
    workspace.persist_config_async(cx);
    workspace.set_info(if enabled {
        "Tips in new chats: On"
    } else {
        "Tips in new chats: Off (Settings → Agents)"
    });
    cx.notify();
}
