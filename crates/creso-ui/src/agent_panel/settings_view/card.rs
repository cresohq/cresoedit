//! Compact provider summary and optional account and install details.
use creso_agents::{CliStatus, ProviderId};
use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::{
    App, Context, Div, Hsla, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder as _, px,
};

use super::DETECTING_LABEL;
use super::search::CODEX_NETWORK_LABEL;
use super::status_badge::{cli_command_preview, format_cli_status_badge};
use crate::agent_panel::{CliTaskProgress, account_login, api_key, provider_icon};
use crate::agent_registry::SharedCliState;
use crate::modals::ActiveModal;
use crate::workspace::CresoWorkspace;

/// Status line and dot color of a provider card.
fn provider_card_status(
    provider: ProviderId,
    status: Option<&CliStatus>,
    task: Option<&CliTaskProgress>,
    cx: &App,
) -> (String, Hsla) {
    let theme = cx.theme();
    let running = task.is_some_and(|t| t.running);
    // Opening this page starts detection; until it reports, the status is unknown.
    let pending = !running
        && cx
            .try_global::<SharedCliState>()
            .is_none_or(|cli| cli.is_pending(provider));
    if pending {
        return (String::from(DETECTING_LABEL), theme.muted_foreground);
    }
    let color = if running {
        theme.primary
    } else if status.is_some_and(CliStatus::is_installed)
        && !status.is_some_and(|s| s.needs_update() && s.can_update_in_app())
    {
        theme.success
    } else {
        theme.warning
    };
    (format_cli_status_badge(status, task, running), color)
}

fn provider_summary(
    provider: ProviderId,
    expanded: bool,
    show_match: bool,
    status: Option<&CliStatus>,
    task: Option<&CliTaskProgress>,
    cx: &Context<'_, CresoWorkspace>,
) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let (badge, color) = provider_card_status(provider, status, task, cx);
    let hover = theme.secondary_hover;
    div()
        .id(("settings-provider-details", provider as usize))
        .flex()
        .flex_1()
        .min_w(px(0.0))
        .items_center()
        .gap_1p5()
        .rounded_sm()
        .when(!show_match, |row| {
            row.cursor_pointer()
                .hover(move |style| style.bg(hover))
                .on_click(cx.listener(move |ws, _, window, cx| {
                    if expanded {
                        if let Some(settings) = account_login::agent_settings_mut(ws) {
                            settings.expanded_providers.remove(&provider);
                            cx.notify();
                        }
                    } else {
                        ws.expand_provider(provider, window, cx);
                    }
                }))
                .child(
                    Icon::new(if expanded {
                        IconName::ChevronDown
                    } else {
                        IconName::ChevronRight
                    })
                    .xsmall()
                    .text_color(muted),
                )
        })
        .child(provider_icon(provider))
        .child(
            div()
                .flex()
                .flex_col()
                .min_w(px(0.0))
                .gap_0p5()
                .text_xs()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .child(div().size(px(7.0)).rounded_full().bg(color))
                        .child(
                            div()
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .child(provider.display_name()),
                        )
                        .child(div().text_color(muted).child(provider.protocol_label())),
                )
                .child(div().text_color(muted).child(badge)),
        )
}

const fn show_task_log(task: &CliTaskProgress, expanded: bool) -> bool {
    (expanded || task.running || matches!(task.last_result, Some((false, _))))
        && (!task.logs.is_empty() || task.last_result.is_some())
}

pub(super) fn render_provider_settings_card(
    ws: &CresoWorkspace,
    provider: ProviderId,
    show_match: bool,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    let expanded = show_match
        || matches!(&ws.modal.active, Some(ActiveModal::Settings(settings)) if settings.expanded_providers.contains(&provider));
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let cli = cx.try_global::<SharedCliState>();
    let status = cli.and_then(|cli| cli.cli_statuses.get(&provider));
    let task = cli.and_then(|cli| cli.cli_tasks.get(&provider));
    let running = task.is_some_and(|t| t.running);
    let summary = provider_summary(provider, expanded, show_match, status, task, cx);

    let mut card = div()
        .flex()
        .flex_col()
        .gap_2()
        .p_2()
        .rounded_md()
        .bg(theme.secondary.opacity(0.45))
        .border_1()
        .border_color(
            if status.is_some_and(|s| s.needs_update() && s.can_update_in_app()) {
                theme.warning
            } else {
                theme.border
            },
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(summary)
                .child(ws.render_provider_cli_actions(provider, status, running, cx)),
        );

    if expanded {
        let can_sign_in = status.is_some_and(CliStatus::is_installed)
            || (provider == ProviderId::Claude
                && cli.is_some_and(|cli| cli.claude_cli_path.is_some()));
        card = card
            .children(api_key::render_api_key_block(ws, provider, cx))
            .child(ws.render_provider_accounts_block(provider, can_sign_in, cx));
        if provider == ProviderId::Codex {
            card = card.child(ws.render_codex_network_setting_row(CODEX_NETWORK_LABEL, cx));
        }
        card = card.child(
            div()
                .text_xs()
                .text_color(muted)
                .child(cli_command_preview(provider, status)),
        );
        if let Some(bin) = status.and_then(|s| s.binary_path.as_ref()) {
            card = card.child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(format!("Binary: {}", bin.display())),
            );
        }
    }

    // Keep sign-in prompts and ongoing work visible even when the user collapses a card.
    if let Some(t) = task.filter(|t| show_task_log(t, expanded)) {
        card = card.child(CresoWorkspace::render_provider_task_log(provider, t, cx));
    }
    card.children(account_login::render_account_code_form(ws, provider, cx))
}

#[cfg(test)]
mod tests {
    use super::{CliTaskProgress, show_task_log};

    #[test]
    fn collapsed_cards_keep_errors_and_running_logs_visible() {
        let mut task = CliTaskProgress::default();
        assert!(!show_task_log(&task, true));
        task.running = true;
        task.logs.push(String::from("Sign in to continue"));
        assert!(show_task_log(&task, false));
        task.running = false;
        task.last_result = Some((false, String::from("Failed")));
        assert!(show_task_log(&task, false));
        task.last_result = Some((true, String::from("Done")));
        assert!(!show_task_log(&task, false));
        assert!(show_task_log(&task, true));
    }
}
