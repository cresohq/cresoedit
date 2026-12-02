//! `Settings → Agents` tab: CLI status detection, 1-click install & update, live logs,
//! browser sign-in, and account profiles for providers with isolated configuration.

use creso_agents::{ALL_PROVIDERS, AccountProfile, CliStatus, ProviderId, update_shell_command};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::{Sizable, input::Input, switch::Switch};
use gpui_kit::{
    Context, Div, FontWeight, InteractiveElement, IntoElement, MouseButton, ParentElement,
    StatefulInteractiveElement, Styled, div, px, relative, rems,
};

use crate::agent_panel::CliTaskProgress;
use crate::agent_panel::provider_icon;
use crate::agent_registry::SharedCliState;
use crate::settings_modal::section::{SettingsSection, settings_page, settings_query_matches};
use crate::workspace::CresoWorkspace;

const CODEX_NETWORK_LABEL: &str = "Codex network access";
const CODEX_NETWORK_KEYWORDS: &[&str] = &["network", "sandbox", "github", "git push", "crates.io"];

impl CresoWorkspace {
    /// Renders the `Settings → Agents` management section.
    pub(crate) fn render_settings_agents(
        &self,
        query: &str,
        cx: &Context<'_, Self>,
    ) -> Option<Div> {
        let mut providers = SettingsSection::new(
            "Providers",
            query,
            &[
                "agent CLI",
                "accounts",
                "install CLI",
                "update CLI",
                "AI CLI Agents",
            ],
        );
        let provider_query = providers.query();
        if provider_query.is_empty() {
            providers.child(self.render_agent_cli_management(cx));
        }
        for provider in ALL_PROVIDERS {
            if settings_query_matches(
                provider_query,
                &[provider.display_name(), provider.as_str()],
            ) || (provider == ProviderId::Codex
                && (settings_query_matches(provider_query, &[CODEX_NETWORK_LABEL])
                    || settings_query_matches(provider_query, CODEX_NETWORK_KEYWORDS)))
            {
                providers.child(self.render_provider_settings_card(provider, cx));
            }
        }

        settings_page([
            providers.finish(cx.theme().muted_foreground),
            self.render_agent_preferences(query, cx),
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
            .is_some_and(|cli| cli.detecting);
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
        let needs_update = status.is_some_and(CliStatus::needs_update);
        let can_update = status.is_some_and(CliStatus::can_update_in_app);
        let task = cx
            .try_global::<SharedCliState>()
            .and_then(|cli| cli.cli_tasks.get(&provider));
        let running = task.is_some_and(|t| t.running);

        let status_badge = format_cli_status_badge(status, task, running);
        let dot_color = if running {
            theme.primary
        } else if needs_update {
            theme.warning
        } else if installed {
            theme.success
        } else {
            theme.warning
        };
        let cmd_preview = if can_update {
            format!("Update cmd: {}", update_shell_command(provider, status))
        } else if installed {
            String::from("Update this installation outside CresoEdit.")
        } else {
            format!("Install cmd: {}", provider.install_shell_command())
        };

        let mut card = div()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .rounded_md()
            .bg(theme.secondary.opacity(0.45))
            .border_1()
            .border_color(if needs_update {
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

        card = card.child(self.render_provider_accounts_block(provider, installed, cx));

        if let Some(t) = task
            && (!t.logs.is_empty() || t.last_result.is_some())
        {
            card = card.child(Self::render_provider_task_log(t, cx));
        }

        card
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

        let enabled = self.agents.profiles.is_provider_enabled(provider);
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
                            this.active_modal = None;
                            this.spawn_agent_session(provider, window, cx);
                        }))
                        .child("New Chat")
                }))
        } else {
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
                    .child(if running {
                        "Installing…"
                    } else {
                        "Install CLI"
                    }),
            )
        }
    }

    fn render_provider_task_log(task: &CliTaskProgress, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let tail: String = task
            .logs
            .iter()
            .rev()
            .take(8)
            .cloned()
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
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
                        "settings-cli-task-log",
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

        if let Some(hint) = provider.terminal_login_hint() {
            return div()
                .pt_2()
                .border_t_1()
                .border_color(theme.border)
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(hint);
        }

        if !provider.supports_isolated_profiles() {
            return self.render_single_account_switch_block(provider, installed, cx);
        }

        let profiles = self.agents.profiles.profiles_for(provider);
        let active_id = self
            .agents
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
            );

        for (idx, profile) in profiles.into_iter().enumerate() {
            let is_active = active_id == Some(profile.id.as_str());
            block = block.child(Self::render_isolated_profile_row(
                provider, idx, profile, is_active, installed, cx,
            ));
        }

        if let Some(input_entity) = self.agents.new_profile_inputs.get(&provider) {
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

    fn render_single_account_switch_block(
        &self,
        provider: ProviderId,
        installed: bool,
        cx: &Context<'_, Self>,
    ) -> Div {
        let theme = cx.theme();
        let fg = theme.foreground;
        let muted = theme.muted_foreground;
        let hover_bg = theme.secondary_hover;
        let hint = self
            .agents
            .profiles
            .active_profile(provider)
            .and_then(|p| p.account_hint.as_deref())
            .unwrap_or("Uses macOS Keychain sign-in");

        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .pt_2()
            .border_t_1()
            .border_color(theme.border)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(fg)
                            .child("Account"),
                    )
                    .child(div().text_xs().text_color(muted).child(hint.to_owned())),
            )
            .child(
                div()
                    .id(("settings-agy-switch-account", provider as usize))
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .bg(theme.secondary)
                    .border_1()
                    .border_color(theme.border)
                    .text_xs()
                    .text_color(if installed { fg } else { muted })
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_bg))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.trigger_agent_account_login(provider, None, cx);
                    }))
                    .child("Switch Account (Browser)"),
            )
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

        let mut row_actions = div().flex().flex_row().items_center().gap_1();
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
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.trigger_agent_account_login(provider, Some(prof_id_login.as_str()), cx);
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

    /// Corner toast when installed agent CLIs have known newer versions.
    fn cli_update_toast_detail(outdated: &[ProviderId], cx: &Context<'_, Self>) -> String {
        if let (Some(provider), 1) = (outdated.first(), outdated.len()) {
            let status = cx
                .try_global::<SharedCliState>()
                .and_then(|cli| cli.cli_statuses.get(provider));
            match (
                status.and_then(|s| s.version.as_deref()),
                status.and_then(|s| s.latest_version.as_deref()),
            ) {
                (Some(current), Some(latest)) => {
                    format!("{} {current} → {latest}", provider.display_name())
                }
                _ => format!("{} has a newer release.", provider.display_name()),
            }
        } else {
            let names: Vec<&str> = outdated
                .iter()
                .map(|provider| provider.display_name())
                .collect();
            format!("{}.", names.join(", "))
        }
    }

    pub(crate) fn render_cli_update_toast(
        &self,
        cx: &Context<'_, Self>,
    ) -> Option<impl IntoElement> {
        if self.agents.cli.update_toast_dismissed
            || cx
                .try_global::<SharedCliState>()
                .is_some_and(|cli| cli.detecting)
        {
            return None;
        }
        let outdated = self.outdated_updatable_clis(cx);
        if outdated.is_empty() {
            return None;
        }
        let theme = cx.theme();
        let fg = theme.popover_foreground;
        let muted = theme.muted_foreground;
        let hover = theme.secondary_hover;
        let title = if outdated.len() == 1 {
            String::from("CLI update available")
        } else {
            format!("{} CLI updates available", outdated.len())
        };
        let detail = Self::cli_update_toast_detail(&outdated, cx);

        Some(
            div()
                .id("cli-update-toast")
                .occlude()
                .w(rems(20.0))
                .max_w(relative(0.92))
                .flex()
                .flex_col()
                .gap_2()
                .p_3()
                .rounded_lg()
                .border_1()
                .border_color(theme.border)
                .bg(theme.popover)
                .text_color(fg)
                .shadow_lg()
                .on_scroll(|_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                .on_click(|_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_start()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_0p5()
                                .flex_1()
                                .min_w(px(0.0))
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(title),
                                )
                                .child(div().text_xs().text_color(muted).child(detail)),
                        )
                        .child(
                            div()
                                .id("cli-update-toast-dismiss")
                                .px_1()
                                .rounded_sm()
                                .cursor_pointer()
                                .text_xs()
                                .text_color(muted)
                                .hover(move |s| s.bg(hover).text_color(fg))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.dismiss_cli_update_toast(cx);
                                }))
                                .child("×"),
                        ),
                )
                .child(Self::render_cli_update_toast_actions(
                    outdated.len() == 1,
                    cx,
                )),
        )
    }

    fn render_cli_update_toast_actions(single_update: bool, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let hover = theme.secondary_hover;
        div()
            .flex()
            .flex_row()
            .justify_end()
            .gap_1p5()
            .child(
                div()
                    .id("cli-update-toast-later")
                    .px_2p5()
                    .py_1()
                    .rounded_sm()
                    .cursor_pointer()
                    .text_xs()
                    .bg(theme.secondary)
                    .text_color(theme.secondary_foreground)
                    .hover(move |s| s.bg(hover))
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.dismiss_cli_update_toast(cx);
                    }))
                    .child("Later"),
            )
            .child(
                div()
                    .id("cli-update-toast-update")
                    .px_2p5()
                    .py_1()
                    .rounded_sm()
                    .cursor_pointer()
                    .text_xs()
                    .bg(theme.primary)
                    .text_color(theme.primary_foreground)
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.update_outdated_clis_from_toast(cx);
                    }))
                    .child(if single_update {
                        "Update"
                    } else {
                        "Update All"
                    }),
            )
    }
}

fn format_cli_status_badge(
    status: Option<&CliStatus>,
    task: Option<&CliTaskProgress>,
    running: bool,
) -> String {
    if running {
        return task.map_or_else(|| String::from("Working…"), |t| t.action_label.clone());
    }
    if let Some(st) = status
        && st.is_installed()
    {
        let ver = st.version.as_deref().unwrap_or("installed");
        let method = st.install_method.map_or("", |m| m.display_name());
        let base = if method.is_empty() {
            ver.to_owned()
        } else {
            format!("{ver} · {method}")
        };
        return if st.needs_update() {
            st.latest_version.as_deref().map_or_else(
                || format!("{base} · update available"),
                |latest| format!("{base} · update to {latest}"),
            )
        } else if st.update_available == Some(false) {
            format!("{base} · up to date")
        } else {
            base
        };
    }
    String::from("Not installed")
}
