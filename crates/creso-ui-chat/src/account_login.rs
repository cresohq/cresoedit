//! Google authorization code entry for the Antigravity CLI login.

use async_channel::Sender;
use creso_agents::ProviderId;
use creso_kit::component::{
    Sizable as _,
    button::Button,
    input::{Input, InputEvent, InputState},
};
use creso_kit::{
    AppContext as _, Div, Entity, ParentElement as _, Styled as _, Subscription, Window, div,
};
use creso_ui_shared::localized_input::LocalizedPlaceholder as _;

use crate::{Chat, ChatContext, ChatRenderContext};
use creso_ui_shared::settings_section::setting_row_layout;

pub struct AccountCodeForm {
    sender: Sender<String>,
    input: Entity<InputState>,
    _enter: Subscription,
}

impl std::fmt::Debug for AccountCodeForm {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AccountCodeForm").finish_non_exhaustive()
    }
}

impl AccountCodeForm {
    pub(super) fn new(
        sender: Sender<String>,
        window: &mut Window,
        cx: &mut ChatContext<'_>,
    ) -> Self {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .localized_placeholder(
                    || tr!("agents.account_login.authorization_code_or_callback_url"),
                    window,
                    cx,
                )
                .masked(true)
        });
        let enter = cx.subscribe_in(&input, window, |ws, _, event, _, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                submit_account_code(ws, cx);
            }
        });
        Self {
            sender,
            input,
            _enter: enter,
        }
    }
}

fn submit_account_code(ws: &mut Chat, cx: &mut ChatContext<'_>) {
    let Some(settings) = ws.provider_settings_mut() else {
        return;
    };
    let Some(form) = &settings.account_code_form else {
        return;
    };
    let value = form.input.read(cx).value();
    let code = value.trim();
    if code.is_empty() || code.contains(['\n', '\r']) {
        return;
    }
    let _ = form.sender.try_send(code.to_owned());
    settings.account_code_form = None;
    cx.notify();
}

pub(super) fn render_account_code_form(
    ws: &Chat,
    provider: ProviderId,
    cx: &ChatRenderContext<'_>,
) -> Option<Div> {
    if provider != ProviderId::Antigravity {
        return None;
    }
    let settings = ws.provider_settings()?;
    let form = settings
        .account_code_form
        .as_ref()
        .filter(|form| !form.sender.is_closed())?;
    Some(
        setting_row_layout(
            div().child(Input::new(&form.input).small()),
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .gap_2()
                .child(
                    Button::new("submit-account-code")
                        .small()
                        .label(tr!("common.continue"))
                        .on_click(cx.listener(|ws, _, _, cx| submit_account_code(ws, cx))),
                )
                .child(
                    Button::new("cancel-account-code")
                        .small()
                        .label(tr!("common.cancel"))
                        .on_click(cx.listener(|ws, _, _, cx| {
                            if let Some(settings) = ws.provider_settings_mut() {
                                settings.account_code_form = None;
                                cx.notify();
                            }
                        })),
                ),
        )
        .gap_x_2(),
    )
}
