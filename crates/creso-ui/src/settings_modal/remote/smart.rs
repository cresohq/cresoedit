//! Smart Connect in Settings → Remote. Only test builds show it.

use creso_core::RemoteAccessConfig;
use creso_kit::component::{
    ActiveTheme, Sizable,
    button::Button,
    input::{Input, InputEvent, InputState},
};
use creso_kit::{
    AppContext as _, ClipboardItem, Context, Div, Entity, ParentElement, Styled, Subscription,
    Window, div, px,
};
use creso_remote::{SmartRelay, SmartStatus};
use creso_ui_agents::phone::Phones;

use super::super::SettingsModalState;
use super::super::controls::{setting_field, setting_field_with_button};
use super::super::section::SettingsSection;
use crate::workspace::CresoWorkspace;

pub(crate) fn build_relay_input(
    workspace: &CresoWorkspace,
    subscriptions: &mut Vec<Subscription>,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) -> Entity<InputState> {
    let relay = workspace.config.remote.smart_connect_relay.clone();
    let input = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder("https://relay.example.workers.dev")
            .default_value(relay)
    });
    subscriptions.push(
        cx.subscribe_in(&input, window, |this, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                apply_relay(this, cx);
            }
        }),
    );
    input
}

pub(super) fn render_section(
    workspace: &CresoWorkspace,
    settings: &SettingsModalState,
    query: &str,
    cx: &Context<'_, CresoWorkspace>,
) -> Option<Div> {
    let mut smart = SettingsSection::new(
        tr_key!("settings.smart.title"),
        query,
        &["smart connect", "relay", "internet", "iroh", "test"],
    );
    smart.row(
        tr_key!("settings.smart.turn_on"),
        &["relay", "internet", "network", "toggle"],
        |label| {
            workspace.render_toggle_row(
                label,
                tr!("settings.smart.explained"),
                "settings-remote-smart-connect",
                workspace.config.remote.has_smart_connect(),
                cx,
                toggle,
            )
        },
    );
    smart.row(
        tr_key!("settings.smart.relay"),
        &["address", "url", "server", "cloudflare"],
        |label| {
            let input = Input::new(&settings.smart_connect_relay_input).aria_label(label);
            workspace.render_setting_row(
                label,
                tr!("settings.smart.relay_explained"),
                setting_field_with_button(
                    setting_field(18.0, input),
                    Button::new("settings-remote-apply-relay")
                        .small()
                        .label(tr!("settings.shared.apply"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            apply_relay(this, cx);
                        })),
                ),
                cx,
            )
        },
    );
    if smart.query().is_empty() {
        let status = Phones::status(cx);
        let text = state_text(
            &workspace.config.remote,
            status.is_serving(),
            status.smart.as_ref(),
        );
        smart.child(render_state(text, status.smart.as_ref(), cx));
    }
    smart.finish(cx.theme().muted_foreground)
}

fn toggle(workspace: &mut CresoWorkspace, _: &mut Window, cx: &mut Context<'_, CresoWorkspace>) {
    let remote = &mut workspace.config.remote;
    remote.smart_connect = Some(!remote.has_smart_connect());
    workspace.persist_config_async(cx);
    cx.notify();
}

fn apply_relay(workspace: &mut CresoWorkspace, cx: &mut Context<'_, CresoWorkspace>) {
    let Some(settings) = workspace.modal.settings() else {
        return;
    };
    let relay = settings.smart_connect_relay_input.read(cx).value();
    relay
        .trim()
        .clone_into(&mut workspace.config.remote.smart_connect_relay);
    workspace.persist_config_async(cx);
    cx.notify();
}

/// What Smart Connect does on this computer now, or why it does nothing.
fn state_text(remote: &RemoteAccessConfig, serves: bool, status: Option<&SmartStatus>) -> String {
    if !remote.has_smart_connect() {
        return tr!("settings.smart.off").into();
    }
    if !serves {
        return tr!("settings.smart.companion_off").into();
    }
    if remote.names_the_way() {
        return tr!("settings.smart.other_way").into();
    }
    let Some(status) = status else {
        return tr!("settings.smart.not_there").into();
    };
    match &status.relay {
        SmartRelay::NotSet => tr!("settings.smart.no_relay").into(),
        SmartRelay::Invalid => tr!("settings.smart.invalid_relay").into(),
        SmartRelay::Connecting => tr!("settings.smart.connecting").into(),
        SmartRelay::Connected => tr!("settings.smart.connected").into(),
        SmartRelay::NotReachable => tr!("settings.smart.not_reachable").into(),
        SmartRelay::Failed(error) => tr!("settings.smart.failed", error),
    }
}

fn render_state(
    text: String,
    status: Option<&SmartStatus>,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    let theme = cx.theme();
    let computer = status.map(|status| status.computer.clone());
    let computer = computer.filter(|computer| !computer.is_empty());
    let box_ = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap_2()
        .px_2p5()
        .py_1p5()
        .rounded_md()
        .bg(theme.sidebar)
        .text_xs()
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .text_color(theme.muted_foreground)
                .child(text),
        );
    let Some(computer) = computer else {
        return box_;
    };
    box_.child(
        Button::new("settings-remote-copy-computer-id")
            .small()
            .label(tr!("settings.smart.copy_id"))
            .tooltip(tr!("settings.smart.copy_id_explained"))
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(computer.clone()));
                this.set_info(tr!("settings.smart.copied_id"));
                cx.notify();
            })),
    )
}

/// Test builds start with Smart Connect where nobody ever chose anything. An older setup keeps it off
/// until the user turns it on.
pub(crate) const fn preselect(remote: &mut RemoteAccessConfig, first_start: bool) {
    if creso_remote::SMART_CONNECT && first_start && remote.smart_connect.is_none() {
        remote.smart_connect = Some(true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_state_has_a_text_of_its_own() {
        let on = RemoteAccessConfig {
            smart_connect: Some(true),
            ..RemoteAccessConfig::default()
        };
        let behind_proxy = RemoteAccessConfig {
            public_url: "https://creso.example.com".into(),
            ..on.clone()
        };
        let with = |relay| SmartStatus {
            computer: "id".into(),
            relay,
        };
        let states = [
            SmartRelay::NotSet,
            SmartRelay::Invalid,
            SmartRelay::Connecting,
            SmartRelay::Connected,
            SmartRelay::NotReachable,
            SmartRelay::Failed("no network".into()),
        ]
        .map(with);
        let mut texts: std::collections::BTreeSet<_> = states
            .iter()
            .map(|status| state_text(&on, true, Some(status)))
            .collect();
        texts.insert(state_text(&RemoteAccessConfig::default(), true, None));
        texts.insert(state_text(&on, false, None));
        texts.insert(state_text(&on, true, None));
        texts.insert(state_text(&behind_proxy, true, None));
        assert_eq!(texts.len(), 10, "{texts:#?}");
    }

    #[test]
    fn only_a_new_setup_of_a_test_build_starts_with_it() {
        for (first_start, before, after) in [
            (true, None, creso_remote::SMART_CONNECT.then_some(true)),
            (true, Some(false), Some(false)),
            (false, None, None),
            (false, Some(true), Some(true)),
        ] {
            let mut remote = RemoteAccessConfig {
                smart_connect: before,
                ..RemoteAccessConfig::default()
            };
            preselect(&mut remote, first_start);
            assert_eq!(remote.smart_connect, after, "{first_start} {before:?}");
        }
    }
}
