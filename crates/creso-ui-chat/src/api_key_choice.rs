//! Choosing between the account's sign-in and the stored API key for one Claude chat, from the
//! chat's account menu (shared rules in `creso_ui_agents::agent_panel::account_menu`).

use creso_agents::{AgentError, LocalSessionId};
use creso_kit::App;
use creso_kit::component::menu::{PopupMenu, PopupMenuItem};
use creso_ui_agents::agent_panel::account_menu::ApiKeyMenu;
pub(crate) use creso_ui_agents::agent_panel::account_menu::StoredApiKeyStatus;
use creso_ui_agents::editor::AppChats as _;

use crate::ChatHandle;

/// What the chat's account chip shows after the profile name.
pub(super) fn chip_mode_suffix(uses_api_key: bool) -> &'static str {
    if uses_api_key {
        tr!("agents.api_key_choice.api_key")
    } else {
        ""
    }
}

/// Adds "Account sign-in" and "API key" to a chat's account menu.
pub(super) fn add_menu_items(
    mut menu: PopupMenu,
    uses_api_key: bool,
    local_id: LocalSessionId,
    workspace: &ChatHandle,
    cx: &App,
) -> PopupMenu {
    let model = ApiKeyMenu::new(uses_api_key, StoredApiKeyStatus::get(&cx.chats_ref()));
    for (label, use_api_key, enabled) in [
        (
            String::from(tr!("agents.api_key_choice.account_sign_in")),
            false,
            true,
        ),
        (model.key_label.text(), true, model.key_enabled),
    ] {
        let ws = workspace.clone();
        menu = menu.item(
            PopupMenuItem::new(label)
                .checked(model.uses_api_key == use_api_key)
                .disabled(!enabled)
                .on_click(move |_, _, cx| {
                    let _ = ws.update(cx, |this, cx| {
                        this.choose_chat_api_key(local_id, use_api_key, cx);
                    });
                }),
        );
    }
    menu
}

/// Keeps the cache in step with the settings form, which reads and writes the key itself.
pub(super) fn record_settings_result(result: &Result<bool, AgentError>, cx: &mut App) {
    if let Ok(stored) = result {
        StoredApiKeyStatus::record(*stored, &mut cx.chats());
    }
}

#[cfg(test)]
mod tests {
    use super::chip_mode_suffix;

    #[test]
    fn the_chip_names_the_key_only_when_the_chat_uses_it() {
        assert_eq!(chip_mode_suffix(true), " · API key");
        assert_eq!(chip_mode_suffix(false), "");
    }
}
