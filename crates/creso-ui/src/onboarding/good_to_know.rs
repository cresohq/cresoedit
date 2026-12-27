//! Final "Good to know" wizard step: concise explanations of key CresoEdit capabilities with
//! action buttons (Remote Companion, Creso Pilot, Local history, Ask your agent, Settings), the GitHub star link,
//! and the macOS shell-command checkbox.

use gpui_kit::component::button::Button;
use gpui_kit::component::{ActiveTheme, Sizable as _};
use gpui_kit::{
    Context, Div, InteractiveElement, ParentElement, StatefulInteractiveElement, Styled, Window,
    div, px,
};

use super::exit::CloseRequest;
use super::{ONBOARDING_GITHUB_URL, terminal_command};
use crate::actions::shortcut_text;
use crate::modals::ActiveModal;
use crate::settings_modal::SettingsCategory;
use crate::workspace::CresoWorkspace;

/// Action triggered by a card on the "Good to know" step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GoodToKnowAction {
    EnableRemoteCompanion,
    OpenCresoPilot,
    OpenLocalHistorySettings,
    OpenSettings,
    /// Opens the agent dock, or turns the built-in MCP server on when it is off.
    AskAgent,
}

/// One actionable callout on the "Good to know" step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct GoodToKnowItem {
    pub(crate) id: &'static str,
    pub(crate) title: creso_i18n::Key,
    pub(crate) detail: creso_i18n::Key,
    pub(crate) action_label: creso_i18n::Key,
    pub(crate) action: GoodToKnowAction,
}

/// Feature callouts shown on the final "Good to know" step. Details support [`shortcut_text`]
/// templates.
pub(crate) const GOOD_TO_KNOW_ITEMS: &[GoodToKnowItem] = &[
    GoodToKnowItem {
        id: "onboarding-gtk-remote",
        title: tr_key!("onboarding.good_to_know.remote_companion"),
        detail: tr_key!("onboarding.good_to_know.pair_your_phone_to_drive_agent"),
        action_label: tr_key!("onboarding.good_to_know.enable_remote_companion"),
        action: GoodToKnowAction::EnableRemoteCompanion,
    },
    GoodToKnowItem {
        id: "onboarding-gtk-pilot",
        title: tr_key!("onboarding.good_to_know.creso_pilot"),
        detail: tr_key!("onboarding.good_to_know.queue_github_issues_for_autonomous"),
        action_label: tr_key!("onboarding.good_to_know.what_is_creso_pilot"),
        action: GoodToKnowAction::OpenCresoPilot,
    },
    GoodToKnowItem {
        id: "onboarding-gtk-local-history",
        title: tr_key!("onboarding.good_to_know.local_history"),
        detail: tr_key!("onboarding.good_to_know.every_file_version_seen_on_disk"),
        action_label: tr_key!("onboarding.good_to_know.local_history_settings"),
        action: GoodToKnowAction::OpenLocalHistorySettings,
    },
    GoodToKnowItem {
        id: "onboarding-gtk-ask-agent",
        title: tr_key!("onboarding.good_to_know.ask_your_agent"),
        detail: tr_key!("onboarding.good_to_know.ask_an_agent_chat_how_anything"),
        action_label: tr_key!("onboarding.good_to_know.open_agent_chat"),
        action: GoodToKnowAction::AskAgent,
    },
    GoodToKnowItem {
        id: "onboarding-gtk-settings",
        title: tr_key!("onboarding.shared.settings"),
        detail: creso_i18n::Key::template("onboarding.good_to_know.settings_detail"),
        action_label: tr_key!("onboarding.good_to_know.open_settings"),
        action: GoodToKnowAction::OpenSettings,
    },
];

/// The button label of `item`: "Ask your agent" turns agent help on while the MCP server is off.
pub(crate) fn action_label(item: &GoodToKnowItem, mcp_on: bool) -> &'static str {
    match item.action {
        GoodToKnowAction::AskAgent if !mcp_on => tr!("onboarding.good_to_know.turn_on_agent_help"),
        _ => item.action_label.text(),
    }
}

/// Renders the "Good to know" step with actionable feature rows, GitHub star link, and the
/// macOS shell-command checkbox. `mcp_on`: the wizard's MCP server checkbox.
pub(super) fn render_step(
    install_command: bool,
    mcp_on: bool,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    let theme = cx.theme();
    let mut list = div().flex().flex_col().gap_2();

    for (index, item) in GOOD_TO_KNOW_ITEMS.iter().enumerate() {
        let action = item.action;
        list = list.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_3()
                .px_3()
                .py_2()
                .rounded_md()
                .border_1()
                .border_color(theme.border)
                .bg(theme.secondary.opacity(0.35))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .min_w(px(0.))
                        .flex_1()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .text_color(theme.foreground)
                                .child(item.title.text()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(shortcut_text(item.detail.text())),
                        ),
                )
                .child(
                    div()
                        .id(("onboarding-gtk-btn-wrap", index))
                        .flex_shrink_0()
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(
                            Button::new(item.id)
                                .xsmall()
                                .label(action_label(item, mcp_on))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    run_action(this, action, window, cx);
                                })),
                        ),
                ),
        );
    }

    div()
        .flex()
        .flex_col()
        .gap_3()
        .child(
            div()
                .text_lg()
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .text_color(theme.foreground)
                .child(tr!("onboarding.good_to_know.good_to_know")),
        )
        .child(list)
        .child(star_row(cx))
        .children(cfg!(target_os = "macos").then(|| terminal_command::render(install_command, cx)))
}

fn star_row(cx: &Context<'_, CresoWorkspace>) -> Div {
    let theme = cx.theme();
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_3()
        .pt_1()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(tr!(
                    "onboarding.good_to_know.if_cresoedit_helps_your_workflow_a"
                )),
        )
        .child(
            div()
                .id("onboarding-github-star")
                .flex_shrink_0()
                .px_2p5()
                .py_1()
                .rounded_md()
                .cursor_pointer()
                .bg(theme.secondary)
                .text_xs()
                .text_color(theme.secondary_foreground)
                .hover(|s| s.bg(cx.theme().secondary_hover))
                .on_click(|_, _, cx| {
                    cx.open_url(ONBOARDING_GITHUB_URL);
                })
                .child(tr!("onboarding.good_to_know.star_on_github")),
        )
}

fn run_action(
    ws: &mut CresoWorkspace,
    action: GoodToKnowAction,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let turn_on_help = if action == GoodToKnowAction::AskAgent
        && let Some(ActiveModal::Onboarding(state)) = &mut ws.modal.active
        && !state.enable_cresoedit_mcp
    {
        // Finishing the wizard applies the checkbox.
        state.enable_cresoedit_mcp = true;
        true
    } else {
        false
    };
    ws.close_onboarding(CloseRequest::Finish, window, cx);
    match action {
        GoodToKnowAction::AskAgent if turn_on_help => {
            ws.set_info(tr!("onboarding.good_to_know.agent_help_is_on_new_chats"));
        }
        GoodToKnowAction::AskAgent => {
            if !ws.config.agent_dock_visible {
                ws.toggle_agent_dock(window, cx);
            }
        }
        GoodToKnowAction::EnableRemoteCompanion => {
            ws.open_settings_modal(window, cx);
            ws.set_settings_category(SettingsCategory::Remote, window, cx);
        }
        GoodToKnowAction::OpenCresoPilot => {
            crate::workspace::pull_requests::open_pilot_view(ws, window, cx);
        }
        GoodToKnowAction::OpenLocalHistorySettings => {
            ws.open_settings_modal(window, cx);
            ws.set_settings_category(SettingsCategory::Files, window, cx);
        }
        GoodToKnowAction::OpenSettings => {
            ws.open_settings_modal(window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{GOOD_TO_KNOW_ITEMS, GoodToKnowAction, ONBOARDING_GITHUB_URL, action_label};

    #[test]
    fn covers_remote_pilot_local_history_settings_and_github() {
        let actions: Vec<_> = GOOD_TO_KNOW_ITEMS.iter().map(|item| item.action).collect();
        assert_eq!(
            actions,
            [
                GoodToKnowAction::EnableRemoteCompanion,
                GoodToKnowAction::OpenCresoPilot,
                GoodToKnowAction::OpenLocalHistorySettings,
                GoodToKnowAction::AskAgent,
                GoodToKnowAction::OpenSettings,
            ]
        );
        let ask = GOOD_TO_KNOW_ITEMS
            .iter()
            .find(|item| item.action == GoodToKnowAction::AskAgent);
        assert_eq!(
            ask.map(|item| action_label(item, true)),
            Some("Open agent chat…")
        );
        assert_eq!(
            ask.map(|item| action_label(item, false)),
            Some("Turn on agent help…")
        );
        let blob: String = GOOD_TO_KNOW_ITEMS
            .iter()
            .flat_map(|item| {
                [item.title, item.detail, item.action_label].map(creso_i18n::Key::text)
            })
            .collect::<Vec<_>>()
            .join(" ");
        assert!(blob.contains("Remote Companion"));
        assert!(blob.contains("Creso Pilot"));
        assert!(blob.contains("Local history"));
        assert!(blob.contains("undo an entire agent turn"));
        assert!(blob.contains("Settings"));
        assert!(blob.contains("Ask your agent"));
        assert!(ONBOARDING_GITHUB_URL.contains("cresohq/cresoedit"));
    }
}
