//! Final "Good to know" wizard step: concise explanations of key CresoEdit capabilities with
//! action buttons (Remote Companion, Creso Pilot, Local history, Settings), the GitHub star link,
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
use crate::settings_modal::SettingsCategory;
use crate::workspace::CresoWorkspace;

/// Action triggered by a card on the "Good to know" step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GoodToKnowAction {
    EnableRemoteCompanion,
    OpenCresoPilot,
    OpenLocalHistorySettings,
    OpenSettings,
}

/// One actionable callout on the "Good to know" step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct GoodToKnowItem {
    pub(crate) id: &'static str,
    pub(crate) title: &'static str,
    pub(crate) detail: &'static str,
    pub(crate) action_label: &'static str,
    pub(crate) action: GoodToKnowAction,
}

/// Feature callouts shown on the final "Good to know" step. Details support [`shortcut_text`]
/// templates.
pub(crate) const GOOD_TO_KNOW_ITEMS: &[GoodToKnowItem] = &[
    GoodToKnowItem {
        id: "onboarding-gtk-remote",
        title: "Remote Companion",
        detail: "Pair your phone to drive agent chats and your workspace over LAN or a secure tunnel.",
        action_label: "Enable Remote Companion…",
        action: GoodToKnowAction::EnableRemoteCompanion,
    },
    GoodToKnowItem {
        id: "onboarding-gtk-pilot",
        title: "Creso Pilot",
        detail: "Queue GitHub issues for autonomous coding-agent runs with provider fallback and worktrees.",
        action_label: "What is Creso Pilot?",
        action: GoodToKnowAction::OpenCresoPilot,
    },
    GoodToKnowItem {
        id: "onboarding-gtk-local-history",
        title: "Local history",
        detail: "Every file version seen on disk is kept locally so you can restore earlier versions or undo an entire agent turn.",
        action_label: "Local history settings…",
        action: GoodToKnowAction::OpenLocalHistorySettings,
    },
    GoodToKnowItem {
        id: "onboarding-gtk-settings",
        title: "Settings",
        detail: "Configure themes, keybindings, Git profiles, agents, extensions, and Remote Companion ({open_settings}).",
        action_label: "Open Settings…",
        action: GoodToKnowAction::OpenSettings,
    },
];

/// Renders the "Good to know" step with actionable feature rows, GitHub star link, and the
/// macOS shell-command checkbox.
pub(super) fn render_step(install_command: bool, cx: &Context<'_, CresoWorkspace>) -> Div {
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
                                .child(item.title),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(shortcut_text(item.detail)),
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
                                .label(item.action_label)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    run_action(this, action, window, cx);
                                })),
                        ),
                ),
        );
    }

    let star_row =
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_3()
            .pt_1()
            .child(div().text_xs().text_color(theme.muted_foreground).child(
                "If CresoEdit helps your workflow, a star on cresohq/cresoedit means a lot.",
            ))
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
                    .child("Star on GitHub"),
            );

    div()
        .flex()
        .flex_col()
        .gap_3()
        .child(
            div()
                .text_lg()
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .text_color(theme.foreground)
                .child("Good to know"),
        )
        .child(list)
        .child(star_row)
        .children(cfg!(target_os = "macos").then(|| terminal_command::render(install_command, cx)))
}

fn run_action(
    ws: &mut CresoWorkspace,
    action: GoodToKnowAction,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    ws.close_onboarding(CloseRequest::Finish, window, cx);
    match action {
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
    use super::{GOOD_TO_KNOW_ITEMS, GoodToKnowAction, ONBOARDING_GITHUB_URL};

    #[test]
    fn covers_remote_pilot_local_history_settings_and_github() {
        let actions: Vec<_> = GOOD_TO_KNOW_ITEMS.iter().map(|item| item.action).collect();
        assert_eq!(
            actions,
            [
                GoodToKnowAction::EnableRemoteCompanion,
                GoodToKnowAction::OpenCresoPilot,
                GoodToKnowAction::OpenLocalHistorySettings,
                GoodToKnowAction::OpenSettings,
            ]
        );
        let blob: String = GOOD_TO_KNOW_ITEMS
            .iter()
            .flat_map(|item| [item.title, item.detail, item.action_label])
            .collect::<Vec<_>>()
            .join(" ");
        assert!(blob.contains("Remote Companion"));
        assert!(blob.contains("Creso Pilot"));
        assert!(blob.contains("Local history"));
        assert!(blob.contains("undo an entire agent turn"));
        assert!(blob.contains("Settings"));
        assert!(ONBOARDING_GITHUB_URL.contains("cresohq/cresoedit"));
    }
}
