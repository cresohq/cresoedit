//! The line under an agent CLI account that says how it is signed in.

use creso_agents::{AccountProfile, ProviderId};
use creso_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, button::Button};
use creso_kit::{Div, ParentElement as _, Styled as _, div};
use creso_ui_agents::editor::AppChats as _;

use crate::{Chat, ChatRenderContext};
use creso_ui_agents::agent_registry::SharedCliState;
use creso_ui_shared::settings_section::setting_row_layout;

pub(super) fn render_single_account_switch_block(
    ws: &Chat,
    provider: ProviderId,
    installed: bool,
    cx: &ChatRenderContext<'_>,
) -> Div {
    let theme = cx.theme();
    let hint = account_hint(ws.agent_state(cx).profiles.active_profile(provider));
    let running = cx
        .chat_state::<SharedCliState>()
        .and_then(|cli| cli.cli_tasks.get(&provider))
        .is_some_and(|task| task.running);

    setting_row_layout(
        div()
            .flex()
            .flex_col()
            .text_xs()
            .child(
                div()
                    .text_color(theme.foreground)
                    .child(tr!("agents.shared.account")),
            )
            .child(
                div()
                    .text_color(theme.muted_foreground)
                    .child(hint.to_owned()),
            ),
        Button::new(("settings-agy-switch-account", provider as usize))
            .small()
            .disabled(!installed || running)
            .label(tr!("agents.account_hint.sign_in_with_google"))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.trigger_agent_account_login(provider, None, window, cx);
            })),
    )
    .pt_2()
    .border_t_1()
    .border_color(theme.border)
}

/// Shown when the account has no hint of its own: the CLI then uses the sign-in it keeps itself,
/// in the Keychain on macOS and in its own files elsewhere.
const SYSTEM_SIGN_IN_HINT: creso_i18n::Key = if cfg!(target_os = "macos") {
    tr_key!("agents.account_hint.uses_macos_keychain_sign_in")
} else {
    tr_key!("agents.account_hint.uses_the_sign_in_saved_by")
};

/// The hint of `profile`, or the platform's default wording.
pub(super) fn account_hint(profile: Option<&AccountProfile>) -> &str {
    profile
        .and_then(|profile| profile.account_hint.as_deref())
        .unwrap_or_else(|| SYSTEM_SIGN_IN_HINT.text())
}

#[cfg(test)]
mod tests {
    use super::{SYSTEM_SIGN_IN_HINT, account_hint};

    #[test]
    fn the_default_names_the_keychain_only_on_macos() {
        assert_eq!(account_hint(None), SYSTEM_SIGN_IN_HINT.text());
        assert_eq!(
            SYSTEM_SIGN_IN_HINT.text().contains("Keychain"),
            cfg!(target_os = "macos")
        );
    }
}
