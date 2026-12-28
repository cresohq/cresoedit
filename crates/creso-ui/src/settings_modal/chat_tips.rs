//! The "Tips in new chats" switch in Settings → Agents → Chat.

use gpui_kit::component::switch::Switch;
use gpui_kit::{Context, Div};

use crate::workspace::CresoWorkspace;

/// Label of the settings row.
pub(super) const LABEL: creso_i18n::Key = tr_key!("settings.shared.tips_in_new_chats");

/// Search keywords of the settings row.
pub(super) const KEYWORDS: &[&str] = &["tip", "hint", "suggestion", "example", "prompt", "try"];

/// The settings row with the switch.
pub(super) fn render_chat_tips_setting_row(
    workspace: &CresoWorkspace,
    label: &'static str,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    workspace.render_switch_row(
        label,
        tr!("settings.chat_tips.show_at_most_one_tip_a"),
        Switch::new("settings-agent-chat-tips")
            .checked(workspace.config.agent_chat_tips)
            .tooltip(tr!("settings.chat_tips.each_tip_is_a_prompt_to")),
        cx,
        |this, enabled, cx| set_chat_tips(this, enabled, cx),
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
    workspace.persist_switch(
        enabled,
        tr!("settings.chat_tips.tips_in_new_chats_on"),
        tr!("settings.chat_tips.tips_in_new_chats_off_settings"),
        cx,
    );
}
