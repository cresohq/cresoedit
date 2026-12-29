//! `Settings → Providers` tab: CLI status detection, 1-click install & update, live logs,
//! browser sign-in, and account profiles for providers with isolated configuration.

use creso_ui_agents::editor::AppChats as _;
use std::collections::HashSet;

use creso_agents::{ALL_PROVIDERS, AccountProfile, CliStatus, ProviderId};
use creso_kit::component::ActiveTheme;
use creso_kit::component::{Sizable, input::Input, switch::Switch};
use creso_kit::{
    Div, InteractiveElement, ParentElement, StatefulInteractiveElement, Styled, div, px,
};

use crate::{AccountCodeForm, ApiKeyForm, CliTaskProgress, api_key};
use crate::{Chat, ChatContext, ChatRenderContext};
use creso_ui_agents::agent_registry::SharedCliState;
use creso_ui_shared::settings_section::SettingsSection;
use creso_ui_shared::settings_section::setting_row_layout;

mod account_hint;
mod card;
mod reset_credits;
mod reset_text;
mod search;
mod status_badge;

use search::{PROVIDERS_KEYWORDS, provider_card_matches};
pub use search::{agent_provider_cards_visible, claude_settings_visible, codex_accounts_visible};
pub(crate) use status_badge::DETECTING_LABEL;
use status_badge::install_button_label;

/// What Settings → Providers shows while the settings are open.
#[derive(Default)]
pub struct ProviderSettings {
    pub(crate) account_code_form: Option<AccountCodeForm>,
    /// The API key form, created on expanding Claude Code.
    pub(crate) api_key_form: Option<ApiKeyForm>,
    pub(crate) expanded_providers: HashSet<ProviderId>,
}

impl std::fmt::Debug for ProviderSettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProviderSettings").finish_non_exhaustive()
    }
}

impl Chat {
    /// A link from a chat and a disclosure click both open the same provider details.
    pub(crate) fn expand_provider(
        &mut self,
        provider: ProviderId,
        window: &mut creso_kit::Window,
        cx: &mut ChatContext<'_>,
    ) {
        let Some(settings) = self.provider_settings_mut() else {
            return;
        };
        settings.expanded_providers.insert(provider);
        if provider == ProviderId::Codex {
            creso_ui_agents::reset_credits::ResetCreditStore::refresh_stale(&mut cx.chats());
        }
        if provider == ProviderId::Claude {
            api_key::open_settings_page(self, window, cx);
        }
        cx.notify();
    }

    /// Renders the providers of `Settings → Providers`. `codex_network_row` draws the setting for
    /// network access of Codex with a label.
    pub fn render_settings_providers(
        &self,
        query: &str,
        codex_network_row: impl Fn(&'static str) -> Div,
        cx: &ChatRenderContext<'_>,
    ) -> Option<Div> {
        let mut providers = SettingsSection::new(
            tr_key!("agents.settings_view.providers"),
            query,
            PROVIDERS_KEYWORDS,
        );
        let provider_query = providers.query();
        if provider_query.is_empty() {
            providers.child(self.render_agent_cli_management(cx));
        }
        for provider in ALL_PROVIDERS {
            if provider_card_matches(provider_query, provider) {
                providers.child(card::render_provider_settings_card(
                    self,
                    provider,
                    !provider_query.is_empty(),
                    &codex_network_row,
                    cx,
                ));
            }
        }

        providers.finish(cx.theme().muted_foreground)
    }

    fn render_agent_cli_management(&self, cx: &ChatRenderContext<'_>) -> Div {
        let theme = cx.theme();
        let fg = theme.foreground;
        let muted = theme.muted_foreground;
        let hover_bg = theme.secondary_hover;

        let updates_pending = self.outdated_updatable_clis(cx).len();
        let detecting = cx
            .chat_state::<SharedCliState>()
            .is_some_and(SharedCliState::detecting);
        let update_all_label = if updates_pending > 0 {
            tr!("agents.settings_view.update_all", updates_pending)
        } else {
            String::from(tr!("agents.shared.update_all"))
        };
        let subtitle = if updates_pending > 0 {
            tr!(
                "agents.settings_view.cli_update_s_available_install_update",
                updates_pending
            )
        } else {
            String::from(tr!(
                "agents.settings_view.expand_a_provider_to_manage_accounts"
            ))
        };

        setting_row_layout(
            div()
                .flex()
                .flex_col()
                .child(
                    div()
                        .text_xs()
                        .font_weight(creso_kit::FontWeight::SEMIBOLD)
                        .text_color(fg)
                        .child(tr!("agents.settings_view.agent_clis")),
                )
                .child(div().text_xs().text_color(muted).child(subtitle)),
            div()
                .flex()
                .flex_row()
                .flex_wrap()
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
                        .child(if detecting {
                            tr!("agents.shared.checking")
                        } else {
                            tr!("agents.settings_view.re_check")
                        }),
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
        .gap_x_2()
    }

    fn render_provider_cli_actions(
        &self,
        provider: ProviderId,
        status: Option<&CliStatus>,
        running: bool,
        cx: &ChatRenderContext<'_>,
    ) -> Div {
        let theme = cx.theme();
        let hover_bg = theme.secondary_hover;
        let needs_update = status.is_some_and(CliStatus::needs_update);
        let update_label = if needs_update {
            tr!("agents.settings_view.update_available")
        } else {
            tr!("common.update")
        };

        let enabled = self.agent_state(cx).profiles.is_provider_enabled(provider);
        let visibility_switch = Switch::new(("settings-cli-enabled", provider as usize))
            .small()
            .checked(enabled)
            .label(tr!("agents.settings_view.enabled"))
            .accessibility_label(tr!(
                "agents.settings_view.enable_chats",
                provider = provider.display_name()
            ))
            .tooltip(tr!("agents.settings_view.show_this_provider_and_its_chats"))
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
                    .min_w(px(0.0))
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
                    .min_w(px(0.0))
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .bg(theme.secondary)
                    .border_1()
                    .border_color(theme.border)
                    .text_xs()
                    .text_color(theme.foreground)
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
                        .min_w(px(0.0))
                        .px_2()
                        .py_1()
                        .rounded_sm()
                        .bg(theme.primary)
                        .text_xs()
                        .text_color(theme.primary_foreground)
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.drop_dialog();
                            this.spawn_agent_session(provider, window, cx);
                        }))
                        .child(tr!("agents.settings_view.new_chat"))
                }))
        } else {
            let install_label = install_button_label(provider, status, running);
            row.child(
                div()
                    .id(("settings-cli-install", provider as usize))
                    .min_w(px(0.0))
                    .px_2p5()
                    .py_1()
                    .rounded_sm()
                    .bg(theme.primary)
                    .text_xs()
                    .text_color(theme.primary_foreground)
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.install_agent_cli(provider, window, cx);
                    }))
                    .child(install_label),
            )
        }
    }

    fn render_provider_task_log(
        provider: ProviderId,
        task: &CliTaskProgress,
        cx: &ChatRenderContext<'_>,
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
                    format!(
                        "[{}]({line})",
                        tr!("agents.settings_view.open_google_sign_in")
                    )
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
            let ws = cx.handle();
            log_box = log_box.child(
                div().text_xs().text_color(theme.muted_foreground).child(
                    creso_kit::component::text::TextView::markdown(
                        ("settings-cli-task-log", provider as usize),
                        crate::conversation::linkify_markdown_urls(&tail),
                    )
                    .selectable(true)
                    .on_link_click(move |url, _, window, cx| {
                        crate::conversation::open_agent_markdown_link(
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
        cx: &ChatRenderContext<'_>,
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
                    .font_weight(creso_kit::FontWeight::SEMIBOLD)
                    .text_color(fg)
                    .child(tr!("agents.settings_view.accounts")),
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
                setting_row_layout(
                    div().child(Input::new(input_entity)),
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
                        .child(tr!("agents.settings_view.add_account")),
                )
                .gap_x_1p5(),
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
        cx: &ChatRenderContext<'_>,
    ) -> Div {
        let theme = cx.theme();
        let fg = theme.foreground;
        let muted = theme.muted_foreground;
        let hint = profile
            .server_url()
            .or(profile.account_hint.as_deref())
            .unwrap_or_else(|| {
                if profile.is_default {
                    tr!("agents.settings_view.standard_cli_directory")
                } else {
                    tr!("agents.settings_view.isolated_profile_directory")
                }
            })
            .to_owned();

        setting_row_layout(
            div()
                .flex()
                .flex_col()
                .child(
                    div()
                        .text_xs()
                        .font_weight(creso_kit::FontWeight::SEMIBOLD)
                        .text_color(fg)
                        .child(if is_active {
                            tr!("agents.settings_view.active", profile = profile.label)
                        } else {
                            profile.label.clone()
                        }),
                )
                .child(div().text_xs().text_color(muted).child(hint))
                .children(reset_credits::credits_lines(provider, profile, cx)),
            Self::render_isolated_profile_actions(provider, idx, profile, is_active, installed, cx),
        )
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
    }

    fn render_isolated_profile_actions(
        provider: ProviderId,
        idx: usize,
        profile: &AccountProfile,
        is_active: bool,
        installed: bool,
        cx: &ChatRenderContext<'_>,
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
            .flex_wrap()
            .items_center()
            .gap_1()
            .children(super::api_key::use_api_key_switch(idx, profile, cx))
            .children(reset_credits::reset_button(provider, idx, profile, cx));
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
                    .child(tr!("agents.settings_view.use")),
            );
        }
        // The account of a model server has no sign-in and goes away with its server.
        if profile.is_model_server() {
            return row_actions;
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
                    tr!("agents.settings_view.sign_in_again")
                } else {
                    tr!("agents.shared.sign_in")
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
