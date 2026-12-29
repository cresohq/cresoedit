//! Compact provider summary and optional account and install details.
use creso_agents::{CliStatus, ProviderId};
use creso_kit::assets::IconName;
use creso_kit::component::{ActiveTheme, Icon, Sizable};
use creso_kit::{
    App, Div, Hsla, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement,
    Styled, div, prelude::FluentBuilder as _, px, rems,
};
use creso_ui_agents::editor::AppChats as _;

use super::DETECTING_LABEL;
use super::search::CODEX_NETWORK_LABEL;
use super::status_badge::{cli_command_preview, format_cli_status_badge};
use crate::{Chat, ChatRenderContext};
use crate::{CliTaskProgress, account_login, api_key, provider_icon};
use creso_ui_agents::agent_registry::SharedCliState;
use creso_ui_shared::settings_section::setting_row_layout;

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
            .chat_state::<SharedCliState>()
            .is_none_or(|cli| cli.is_pending(provider));
    if pending {
        return (String::from(DETECTING_LABEL.text()), theme.muted_foreground);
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
    cx: &ChatRenderContext<'_>,
) -> impl IntoElement + Styled + use<> {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let (badge, color) = provider_card_status(provider, status, task, cx);
    let hover = theme.secondary_hover;
    div()
        .id(("settings-provider-details", provider as usize))
        .flex()
        .flex_wrap()
        .items_center()
        .gap_1p5()
        .rounded_sm()
        .when(!show_match, |row| {
            row.cursor_pointer()
                .hover(move |style| style.bg(hover))
                .on_click(cx.listener(move |ws, _, window, cx| {
                    if expanded {
                        if let Some(settings) = ws.provider_settings_mut() {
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
        .child(summary_text(
            provider.display_name(),
            provider.protocol_label(),
            badge,
            color,
            muted,
        ))
}

/// Width the text of a card keeps next to the provider icon; a narrower card puts it below.
const SUMMARY_TEXT_MIN_REMS: f32 = 6.0;

/// Name, protocol, and status of a provider. In a narrow card, the protocol moves below the name.
fn summary_text(
    name: &'static str,
    protocol: &'static str,
    status: String,
    dot: Hsla,
    muted: Hsla,
) -> Div {
    let name = div()
        .flex()
        .items_center()
        .gap_1p5()
        .min_w(px(0.0))
        .child(div().size(px(7.0)).flex_shrink_0().rounded_full().bg(dot))
        .child(
            div()
                .min_w(px(0.0))
                .font_weight(creso_kit::FontWeight::SEMIBOLD)
                .child(name),
        );
    div()
        .flex()
        .flex_col()
        .flex_1()
        .flex_basis(rems(SUMMARY_TEXT_MIN_REMS))
        .min_w(px(0.0))
        .gap_0p5()
        .text_xs()
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x_1p5()
                .child(name)
                .child(div().min_w(px(0.0)).text_color(muted).child(protocol)),
        )
        .child(div().text_color(muted).child(status))
}

/// Places the switch and buttons of a card right of its summary, or below it in a narrow card.
fn card_header(summary: impl IntoElement + Styled, actions: Div) -> Div {
    setting_row_layout(summary, actions).gap_x_2()
}

const fn show_task_log(task: &CliTaskProgress, expanded: bool) -> bool {
    (expanded || task.running || matches!(task.last_result, Some((false, _))))
        && (!task.logs.is_empty() || task.last_result.is_some())
}

pub(super) fn render_provider_settings_card(
    ws: &Chat,
    provider: ProviderId,
    show_match: bool,
    codex_network_row: &dyn Fn(&'static str) -> Div,
    cx: &ChatRenderContext<'_>,
) -> Div {
    let expanded = show_match
        || ws
            .provider_settings()
            .is_some_and(|settings| settings.expanded_providers.contains(&provider));
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let cli = cx.chat_state::<SharedCliState>();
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
        .child(card_header(
            summary,
            ws.render_provider_cli_actions(provider, status, running, cx),
        ));

    if expanded {
        let can_sign_in = status.is_some_and(CliStatus::is_installed)
            || (provider == ProviderId::Claude
                && cli.is_some_and(|cli| cli.claude_cli_path.is_some()));
        card = card
            .children(api_key::render_api_key_block(ws, provider, cx))
            .child(ws.render_provider_accounts_block(provider, can_sign_in, cx));
        if provider == ProviderId::Codex {
            card = card.child(codex_network_row(CODEX_NETWORK_LABEL.text()));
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
                    .child(tr!("agents.card.binary", bin = bin.display())),
            );
        }
    }

    // Keep sign-in prompts and ongoing work visible even when the user collapses a card.
    if let Some(t) = task.filter(|t| show_task_log(t, expanded)) {
        card = card.child(Chat::render_provider_task_log(provider, t, cx));
    }
    card.children(account_login::render_account_code_form(ws, provider, cx))
}

#[cfg(test)]
mod tests;
