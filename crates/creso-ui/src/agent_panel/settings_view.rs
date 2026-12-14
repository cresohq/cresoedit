//! `Settings → Agents` tab: CLI status detection, 1-click install & update, live logs,
//! browser sign-in, and account profiles for providers with isolated configuration.

use creso_agents::{
    ALL_PROVIDERS, AccountProfile, CLAUDE_CLI_DETECTED_DETAIL, CliStatus, PI_CLI_DETECTED_DETAIL,
    ProviderId,
};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::{Sizable, input::Input, switch::Switch};
use gpui_kit::{
    App, Context, Div, Hsla, InteractiveElement, ParentElement, StatefulInteractiveElement, Styled,
    div, px,
};

use crate::agent_panel::{CliTaskProgress, provider_icon};
use crate::agent_registry::SharedCliState;
use crate::settings_modal::section::{SettingsSection, settings_page};
use crate::workspace::CresoWorkspace;

mod account_hint;
mod search;
mod status_badge;

pub(crate) use search::agent_provider_cards_visible;
use search::{CODEX_NETWORK_LABEL, PROVIDERS_KEYWORDS, provider_card_matches};
pub(crate) use status_badge::DETECTING_LABEL;
use status_badge::{cli_command_preview, format_cli_status_badge};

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

impl CresoWorkspace {
    /// Renders the `Settings → Agents` management section.
    pub(crate) fn render_settings_agents(
        &self,
        query: &str,
        cx: &Context<'_, Self>,
    ) -> Option<Div> {
        let mut providers = SettingsSection::new("Providers", query, PROVIDERS_KEYWORDS);
        let provider_query = providers.query();
        if provider_query.is_empty() {
            providers.child(self.render_agent_cli_management(cx));
        }
        for provider in ALL_PROVIDERS {
            if provider_card_matches(provider_query, provider) {
                providers.child(self.render_provider_settings_card(provider, cx));
            }
        }

        settings_page([
            providers.finish(cx.theme().muted_foreground),
            self.render_agent_preferences(query, cx),
            self.render_github_settings(query, cx),
        ])
    }

    fn render_agent_cli_management(&self, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let fg = theme.foreground;
        let muted = theme.muted_foreground;
        let hover_bg = theme.secondary_hover;

        let updates_pending = self.outdated_updatable_clis(cx).len();
        let detecting = cx
            .try_global::<SharedCliState>()
            .is_some_and(SharedCliState::detecting);
        let update_all_label = if updates_pending > 0 {
            format!("Update All ({updates_pending})")
        } else {
            String::from("Update All")
        };
        let subtitle = if updates_pending > 0 {
            format!(
                "{updates_pending} CLI update(s) available. Install, update, and manage accounts."
            )
        } else {
            String::from("Install, update, and manage accounts for your coding agents.")
        };

        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(fg)
                            .child("Agent setup"),
                    )
                    .child(div().text_xs().text_color(muted).child(subtitle)),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap_1p5()
                    .child(
                        div()
                            .id("settings-agents-refresh-all")
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .bg(theme.secondary)
                            .border_1()
                            .border_color(theme.border)
                            .text_xs()
                            .text_color(fg)
                            .cursor_pointer()
                            .hover(move |s| s.bg(hover_bg))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.refresh_cli_statuses_async(cx);
                            }))
                            .child(if detecting { "Checking…" } else { "Re-check" }),
                    )
                    .child(
                        div()
                            .id("settings-agents-update-all")
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .bg(theme.primary)
                            .text_xs()
                            .text_color(theme.primary_foreground)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.update_all_installed_clis(cx);
                            }))
                            .child(update_all_label),
                    ),
            )
    }

    fn render_provider_settings_card(&self, provider: ProviderId, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let fg = theme.foreground;
        let muted = theme.muted_foreground;
        let status = cx
            .try_global::<SharedCliState>()
            .and_then(|cli| cli.cli_statuses.get(&provider));
        let installed = status.is_some_and(CliStatus::is_installed);
        let needs_in_app_update = status.is_some_and(|s| s.needs_update() && s.can_update_in_app());
        let can_sign_in = installed
            || (provider == ProviderId::Claude
                && cx
                    .try_global::<SharedCliState>()
                    .is_some_and(|cli| cli.claude_cli_path.is_some()));
        let task = cx
            .try_global::<SharedCliState>()
            .and_then(|cli| cli.cli_tasks.get(&provider));
        let running = task.is_some_and(|t| t.running);
        let (status_badge, dot_color) = provider_card_status(provider, status, task, cx);
        let cmd_preview = cli_command_preview(provider, status);

        let mut card = div()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .rounded_md()
            .bg(theme.secondary.opacity(0.45))
            .border_1()
            .border_color(if needs_in_app_update {
                theme.warning
            } else {
                theme.border
            })
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_1p5()
                                    .child(provider_icon(provider))
                                    .child(div().w(px(7.0)).h(px(7.0)).rounded_full().bg(dot_color))
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                            .text_color(fg)
                                            .child(provider.display_name()),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(muted)
                                            .child(provider.protocol_label()),
                                    ),
                            )
                            .child(div().text_xs().text_color(muted).child(status_badge)),
                    )
                    .child(self.render_provider_cli_actions(provider, status, running, cx)),
            )
            .child(div().text_xs().text_color(muted).child(cmd_preview));

        if let Some(bin) = status.and_then(|s| s.binary_path.as_ref()) {
            card = card.child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(format!("Binary: {}", bin.display())),
            );
        }

        if provider == ProviderId::Codex {
            card = card.child(self.render_codex_network_setting_row(CODEX_NETWORK_LABEL, cx));
        }
        card = card.children(super::api_key::render_api_key_block(self, provider, cx));
        card = card.child(self.render_provider_accounts_block(provider, can_sign_in, cx));

        if let Some(t) = task
            && (!t.logs.is_empty() || t.last_result.is_some())
        {
            card = card.child(Self::render_provider_task_log(provider, t, cx));
        }

        card.children(super::account_login::render_account_code_form(
            self, provider, cx,
        ))
    }

    fn render_provider_cli_actions(
        &self,
        provider: ProviderId,
        status: Option<&CliStatus>,
        running: bool,
        cx: &Context<'_, Self>,
    ) -> Div {
        let theme = cx.theme();
        let fg = theme.foreground;
        let hover_bg = theme.secondary_hover;
        let needs_update = status.is_some_and(CliStatus::needs_update);
        let update_label = if needs_update {
            "Update available"
        } else {
            "Update"
        };

        let enabled = self.agent_state(cx).profiles.is_provider_enabled(provider);
        let visibility_switch = Switch::new(("settings-cli-enabled", provider as usize))
            .small()
            .checked(enabled)
            .label("Enabled")
            .accessibility_label(format!("Enable {} chats", provider.display_name()))
            .tooltip("Show this provider and its chats in the agent workspace.")
            .on_change(cx.listener(move |this, enabled, _, cx| {
                this.set_agent_provider_enabled(provider, *enabled, cx);
            }));
        let row = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap_1p5()
            .child(visibility_switch);

        if let Some(status) = status.filter(|status| status.is_installed()) {
            let update_btn = if needs_update {
                div()
                    .id(("settings-cli-update", provider as usize))
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .bg(theme.primary)
                    .text_xs()
                    .text_color(theme.primary_foreground)
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.update_agent_cli(provider, cx);
                    }))
                    .child(update_label)
            } else {
                div()
                    .id(("settings-cli-update", provider as usize))
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .bg(theme.secondary)
                    .border_1()
                    .border_color(theme.border)
                    .text_xs()
                    .text_color(fg)
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_bg))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.update_agent_cli(provider, cx);
                    }))
                    .child(update_label)
            };
            row.children(status.can_update_in_app().then_some(update_btn))
                .children(enabled.then(|| {
                    div()
                        .id(("settings-cli-launch", provider as usize))
                        .px_2()
                        .py_1()
                        .rounded_sm()
                        .bg(theme.primary)
                        .text_xs()
                        .text_color(theme.primary_foreground)
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.modal.active = None;
                            this.spawn_agent_session(provider, window, cx);
                        }))
                        .child("New Chat")
                }))
        } else {
            let install_label = install_button_label(provider, status, running);
            row.child(
                div()
                    .id(("settings-cli-install", provider as usize))
                    .px_2p5()
                    .py_1()
                    .rounded_sm()
                    .bg(theme.primary)
                    .text_xs()
                    .text_color(theme.primary_foreground)
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.install_agent_cli(provider, cx);
                    }))
                    .child(install_label),
            )
        }
    }

    fn render_provider_task_log(
        provider: ProviderId,
        task: &CliTaskProgress,
        cx: &Context<'_, Self>,
    ) -> Div {
        let theme = cx.theme();
        let tail: String = task
            .logs
            .iter()
            .skip(task.logs.len().saturating_sub(8))
            .map(|line| {
                if provider == ProviderId::Antigravity
                    && line.starts_with("https://accounts.google.com/")
                {
                    format!("[Open Google sign-in]({line})")
                } else {
                    line.clone()
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        let mut log_box = div()
            .flex()
            .flex_col()
            .gap_1()
            .p_2()
            .rounded_sm()
            .bg(theme.background)
            .border_1()
            .border_color(theme.border);
        if let Some((ok, msg)) = &task.last_result {
            log_box = log_box.child(
                div()
                    .text_xs()
                    .text_color(if *ok { theme.success } else { theme.danger })
                    .child(msg.clone()),
            );
        }
        if !tail.is_empty() {
            let ws = cx.weak_entity();
            log_box = log_box.child(
                div().text_xs().text_color(theme.muted_foreground).child(
                    gpui_kit::component::text::TextView::markdown(
                        ("settings-cli-task-log", provider as usize),
                        crate::agent_panel::conversation::linkify_markdown_urls(&tail),
                    )
                    .selectable(true)
                    .on_link_click(move |url, _, window, cx| {
                        crate::agent_panel::conversation::open_agent_markdown_link(
                            &ws,
                            url.as_ref(),
                            window,
                            cx,
                        );
                    }),
                ),
            );
        }
        log_box
    }

    fn render_provider_accounts_block(
        &self,
        provider: ProviderId,
        installed: bool,
        cx: &Context<'_, Self>,
    ) -> Div {
        let theme = cx.theme();
        let fg = theme.foreground;

        let terminal_hint = provider.terminal_login_hint();
        if !provider.supports_isolated_profiles() {
            return terminal_hint.map_or_else(
                || account_hint::render_single_account_switch_block(self, provider, installed, cx),
                |hint| {
                    div()
                        .pt_2()
                        .border_t_1()
                        .border_color(theme.border)
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(hint)
                },
            );
        }

        let profiles = self.agent_state(cx).profiles.profiles_for(provider);
        let active_id = self
            .agent_state(cx)
            .profiles
            .active_profile(provider)
            .map(|p| p.id.as_str());

        let mut block = div()
            .flex()
            .flex_col()
            .gap_1p5()
            .pt_2()
            .border_t_1()
            .border_color(theme.border)
            .child(
                div()
                    .text_xs()
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .text_color(fg)
                    .child("Accounts"),
            )
            .children(terminal_hint.map(|hint| {
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(hint)
            }));

        for (idx, profile) in profiles.into_iter().enumerate() {
            let is_active = active_id == Some(profile.id.as_str());
            block = block.child(Self::render_isolated_profile_row(
                provider, idx, profile, is_active, installed, cx,
            ));
        }

        if let Some(input_entity) = self.agent_state(cx).new_profile_inputs.get(&provider) {
            block = block.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1p5()
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .child(Input::new(input_entity)),
                    )
                    .child(
                        div()
                            .id(("profile-add-btn", provider as usize))
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .bg(theme.primary)
                            .text_xs()
                            .text_color(theme.primary_foreground)
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.add_agent_profile(provider, window, cx);
                            }))
                            .child("+ Add Account"),
                    ),
            );
        }

        block
    }

    fn render_isolated_profile_row(
        provider: ProviderId,
        idx: usize,
        profile: &AccountProfile,
        is_active: bool,
        installed: bool,
        cx: &Context<'_, Self>,
    ) -> Div {
        let theme = cx.theme();
        let fg = theme.foreground;
        let muted = theme.muted_foreground;
        let hint = profile
            .account_hint
            .as_deref()
            .unwrap_or(if profile.is_default {
                "Standard CLI directory"
            } else {
                "Isolated profile directory"
            })
            .to_owned();

        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .px_2()
            .py_1()
            .rounded_sm()
            .bg(if is_active {
                theme.tab_active
            } else {
                theme.background
            })
            .border_1()
            .border_color(if is_active {
                theme.primary
            } else {
                theme.border
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(fg)
                            .child(if is_active {
                                format!("● {} (Active)", profile.label)
                            } else {
                                profile.label.clone()
                            }),
                    )
                    .child(div().text_xs().text_color(muted).child(hint)),
            )
            .child(Self::render_isolated_profile_actions(
                provider, idx, profile, is_active, installed, cx,
            ))
    }

    fn render_isolated_profile_actions(
        provider: ProviderId,
        idx: usize,
        profile: &AccountProfile,
        is_active: bool,
        installed: bool,
        cx: &Context<'_, Self>,
    ) -> Div {
        let theme = cx.theme();
        let fg = theme.foreground;
        let muted = theme.muted_foreground;
        let hover_bg = theme.secondary_hover;
        let prof_id_select = profile.id.clone();
        let prof_id_login = profile.id.clone();
        let prof_id_delete = profile.id.clone();

        let mut row_actions = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .children(super::api_key::use_api_key_switch(idx, profile, cx));
        if !is_active {
            row_actions = row_actions.child(
                div()
                    .id(("profile-use", (provider as usize) * 100 + idx))
                    .px_1p5()
                    .py_0p5()
                    .rounded_sm()
                    .bg(theme.secondary)
                    .border_1()
                    .border_color(theme.border)
                    .text_xs()
                    .text_color(fg)
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_bg))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.select_agent_profile(provider, &prof_id_select, cx);
                    }))
                    .child("Use"),
            );
        }
        row_actions = row_actions.child(
            div()
                .id(("profile-login", (provider as usize) * 100 + idx))
                .px_1p5()
                .py_0p5()
                .rounded_sm()
                .bg(theme.secondary)
                .border_1()
                .border_color(theme.border)
                .text_xs()
                .text_color(if installed { fg } else { muted })
                .cursor_pointer()
                .hover(move |s| s.bg(hover_bg))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.trigger_agent_account_login(
                        provider,
                        Some(prof_id_login.as_str()),
                        window,
                        cx,
                    );
                }))
                .child(if profile.account_hint.is_some() {
                    "Sign In Again"
                } else {
                    "Sign In"
                }),
        );
        if !profile.is_default {
            row_actions = row_actions.child(
                div()
                    .id(("profile-del", (provider as usize) * 100 + idx))
                    .px_1p5()
                    .py_0p5()
                    .rounded_sm()
                    .text_xs()
                    .text_color(theme.danger)
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_bg))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.delete_agent_profile(&prof_id_delete, cx);
                    }))
                    .child("×"),
            );
        }
        row_actions
    }
}

fn install_button_label(
    provider: ProviderId,
    status: Option<&CliStatus>,
    running: bool,
) -> &'static str {
    if running {
        "Installing…"
    } else if (provider == ProviderId::Claude
        && status.and_then(|s| s.detail.as_deref()) == Some(CLAUDE_CLI_DETECTED_DETAIL))
        || (provider == ProviderId::Pi
            && status.and_then(|s| s.detail.as_deref()) == Some(PI_CLI_DETECTED_DETAIL))
    {
        "Install Adapter"
    } else {
        "Install CLI"
    }
}
