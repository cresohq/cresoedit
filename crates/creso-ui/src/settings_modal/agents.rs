use super::controls::button_group;
use super::section::SettingsSection;
use super::{agent_picker, chat_tips, handoff_files, message_times, routines};
use crate::actions::shortcut_text;
use crate::workspace::CresoWorkspace;
use creso_core::ClockFormat;
use creso_github::GhStatus;
use creso_ui_shared::gh_status::SharedGhStatus;
use gpui_kit::component::button::{Button, ButtonVariants};

/// Characters added or removed per click on the chat tooltip length stepper.
const TOOLTIP_CHARS_STEP: usize = 8;
use gpui_kit::component::{ActiveTheme, Sizable, switch::Switch};
use gpui_kit::{Context, Div, ParentElement, Styled, div, rems};

impl CresoWorkspace {
    pub(crate) fn render_agent_preferences(
        &self,
        query: &str,
        cx: &Context<'_, Self>,
    ) -> Option<Div> {
        let mut section =
            SettingsSection::new(tr_key!("settings.agents.chat"), query, &["preferences"]);
        section.row(
            tr_key!("settings.shared.chat_input_font_size"),
            &["agent input font size", "composer"],
            |label| self.render_agent_input_font_setting_row(label, cx),
        );
        section.row(
            tr_key!("settings.shared.chat_tooltip_length"),
            &["tooltip", "hover", "title", "characters", "truncate"],
            |label| self.render_agent_tooltip_length_setting_row(label, cx),
        );
        section.row(
            tr_key!("settings.shared.chat_tabs"),
            &[
                "tabs", "compact", "expanded", "one row", "scroll", "wrap", "dock",
            ],
            |label| self.render_agent_chat_tabs_setting_row(label, cx),
        );
        section.row(
            tr_key!("settings.shared.clock_format"),
            &["time", "12 hour", "24 hour", "am pm", "archive", "date"],
            |label| self.render_clock_format_setting_row(label, cx),
        );
        section.row(message_times::LABEL, message_times::KEYWORDS, |label| {
            message_times::render_message_times_setting_row(self, label, cx)
        });
        section.row(chat_tips::LABEL, chat_tips::KEYWORDS, |label| {
            chat_tips::render_chat_tips_setting_row(self, label, cx)
        });
        section.row(
            tr_key!("settings.shared.file_menu_on"),
            &[
                "mention", "attach", "files", "folders", "at sign", "composer",
            ],
            |label| self.render_agent_file_mentions_setting_row(label, cx),
        );
        let muted = cx.theme().muted_foreground;
        let chat = section.finish(muted);
        let mut section = SettingsSection::new(
            tr_key!("settings.agents.automation"),
            query,
            &["preferences"],
        );
        section.row(
            tr_key!("settings.shared.planned_messages"),
            &["schedule", "send later", "clock", "planned"],
            |label| self.render_planned_messages_setting_row(label, cx),
        );
        section.row(
            tr_key!("settings.shared.continue_after_usage_limit"),
            &[
                "usage limit",
                "rate limit",
                "quota",
                "reset",
                "continue",
                "auto",
                "retry",
            ],
            |label| self.render_continue_after_usage_limit_setting_row(label, cx),
        );
        section.row(handoff_files::LABEL, handoff_files::KEYWORDS, |label| {
            handoff_files::render_handoff_files_setting_row(self, label, cx)
        });
        section.row(
            tr_key!("settings.shared.routines"),
            &[
                "routines",
                "schedule",
                "recurring",
                "repeat",
                "cron",
                "daily",
            ],
            |label| routines::render_routines_setting_row(self, label, cx),
        );
        let automation = section.finish(muted);
        super::section::settings_page([chat, automation, self.render_model_preferences(query, cx)])
    }

    fn render_model_preferences(&self, query: &str, cx: &Context<'_, Self>) -> Option<Div> {
        let mut section = SettingsSection::new(
            tr_key!("settings.agents.models_and_agents"),
            query,
            &["preferences"],
        );
        section.row(
            tr_key!("settings.agents.commit_message_agent"),
            &["git commit", "generate commit message"],
            |label| self.render_commit_message_agent_setting_row(label, cx),
        );
        section.row(
            tr_key!("settings.agents.inline_edit_agent"),
            &[
                "edit with agent",
                "selection",
                "inline",
                "rewrite",
                "merge conflict",
            ],
            |label| self.render_inline_edit_agent_setting_row(label, cx),
        );
        section.row(
            tr_key!("settings.agents.inline_edit_model"),
            &["edit with agent", "selection", "inline", "fast model"],
            |label| self.render_inline_edit_model_setting_row(label, cx),
        );
        section.finish(cx.theme().muted_foreground)
    }

    fn render_planned_messages_setting_row(
        &self,
        label: &'static str,
        cx: &Context<'_, Self>,
    ) -> Div {
        let enabled = self.config.planned_messages_enabled;
        let switch = Switch::new("settings-planned-messages")
            .small()
            .checked(enabled)
            .accessibility_label(String::from(tr!("settings.shared.planned_messages")))
            .tooltip(tr!("settings.agents.show_a_clock_in_the_agent"))
            .on_change(cx.listener(|this, enabled, _, cx| {
                this.set_planned_messages_enabled(*enabled, cx);
            }));
        self.render_setting_row(
            label,
            tr!("settings.agents.schedule_agent_prompts_for_a_later"),
            switch,
            cx,
        )
    }

    fn render_continue_after_usage_limit_setting_row(
        &self,
        label: &'static str,
        cx: &Context<'_, Self>,
    ) -> Div {
        let enabled = self.config.continue_after_usage_limit;
        let switch = Switch::new("settings-continue-after-usage-limit")
            .small()
            .checked(enabled)
            .accessibility_label(String::from(tr!(
                "settings.shared.continue_after_usage_limit"
            )))
            .tooltip(tr!("settings.agents.wait_until_a_known_quota_reset"))
            .on_change(cx.listener(|this, enabled, _, cx| {
                this.set_continue_after_usage_limit(*enabled, cx);
            }));
        self.render_setting_row(
            label,
            tr!("settings.agents.wait_for_a_known_quota_reset"),
            switch,
            cx,
        )
    }

    fn render_agent_file_mentions_setting_row(
        &self,
        label: &'static str,
        cx: &Context<'_, Self>,
    ) -> Div {
        let switch = Switch::new("settings-agent-file-mentions")
            .small()
            .checked(self.config.agent_file_mentions)
            .accessibility_label(String::from(tr!("settings.shared.file_menu_on")))
            .tooltip(tr!("settings.agents.typing_in_the_agent_composer_lists"))
            .on_change(cx.listener(|this, enabled, _, cx| {
                this.config.agent_file_mentions = *enabled;
                this.persist_config_async(cx);
                this.set_info(if *enabled {
                    tr!("settings.agents.file_menu_on_on")
                } else {
                    tr!("settings.agents.file_menu_on_off")
                });
                cx.notify();
            }));
        self.render_setting_row(
            label,
            tr!("settings.agents.attach_project_files_and_folders_by"),
            switch,
            cx,
        )
    }

    fn render_agent_input_font_setting_row(
        &self,
        label: &'static str,
        cx: &Context<'_, Self>,
    ) -> Div {
        let font_size = self.config.agent_input_font_size;
        let steps = div()
            .flex()
            .items_center()
            .gap_1()
            .child(Self::render_step_button(
                "settings-agent-input-font-dec",
                "−",
                cx,
                |this, _, cx| this.adjust_agent_input_font_size(-1.0, cx),
            ))
            .child(
                div()
                    .w(rems(3.25))
                    .flex()
                    .justify_center()
                    .text_xs()
                    .child(tr!(
                        "settings.agents.px",
                        font_size = format_args!("{font_size:.0}")
                    )),
            )
            .child(Self::render_step_button(
                "settings-agent-input-font-inc",
                "+",
                cx,
                |this, _, cx| this.adjust_agent_input_font_size(1.0, cx),
            ));
        self.render_setting_row(
            label,
            tr!("settings.agents.text_in_the_chat_composer"),
            steps,
            cx,
        )
    }

    pub(crate) fn render_codex_network_setting_row(
        &self,
        label: &'static str,
        cx: &Context<'_, Self>,
    ) -> Div {
        let enabled = self.agent_state(cx).profiles.codex_network_access;
        let switch = Switch::new("settings-codex-network")
            .small()
            .checked(enabled)
            .accessibility_label(String::from(tr!(
                "settings.agents.allow_codex_network_access"
            )))
            .tooltip(tr!("settings.agents.lets_codex_resolve_hosts_and_push"))
            .on_change(cx.listener(|this, enabled, _, cx| {
                this.set_codex_network_access(*enabled, cx);
            }));
        self.render_setting_row(
            label,
            tr!("settings.agents.allow_git_push_crates_io_and"),
            switch,
            cx,
        )
    }

    fn render_commit_message_agent_setting_row(
        &self,
        label: &'static str,
        cx: &Context<'_, Self>,
    ) -> Div {
        let current = self.config.commit_message_agent.as_str();
        let pills = agent_picker::agent_pills(
            self,
            "settings-commit-agent",
            current,
            |this, provider, cx| {
                this.config.commit_message_agent =
                    provider.map_or_else(String::new, |p| p.as_str().to_owned());
                this.persist_config_async(cx);
                cx.notify();
            },
            cx,
        );
        let hint = match (current.is_empty(), self.resolve_commit_message_provider(cx)) {
            (true, Some(provider)) => tr!(
                "settings.agents.uses_automatically",
                provider = provider.display_name()
            ),
            (true, None) => String::from(tr!("settings.agents.install_an_agent_cli_to_enable")),
            (false, _) => String::from(tr!("settings.agents.runs_in_the_background_no_chat")),
        };
        self.render_setting_row(label, &hint, pills, cx)
    }

    fn render_inline_edit_agent_setting_row(
        &self,
        label: &'static str,
        cx: &Context<'_, Self>,
    ) -> Div {
        let current = self.config.inline_edit_agent.as_str();
        let pills = agent_picker::agent_pills(
            self,
            "settings-inline-edit-agent",
            current,
            |this, provider, cx| {
                let id = provider.map_or_else(String::new, |p| p.as_str().to_owned());
                if this.config.inline_edit_agent != id {
                    // A model belongs to one provider.
                    this.config.inline_edit_model.clear();
                }
                this.config.inline_edit_agent = id;
                if let Some(provider) = provider {
                    crate::pilot::ModelCatalog::ensure(provider, cx);
                }
                this.persist_config_async(cx);
                cx.notify();
            },
            cx,
        );
        let resolved = self.resolve_oneshot_provider(current, cx);
        let hint = match (current.is_empty(), resolved) {
            (true, Some(provider)) => tr!(
                "settings.agents.edit_with_agent_and_resolve_with",
                shortcut_text = shortcut_text("{edit_with_agent}"),
                provider = provider.display_name()
            ),
            (true, None) => String::from(tr!("settings.agents.install_an_agent_cli_to_use")),
            (false, _) => String::from(tr!("settings.agents.runs_in_the_background_no_chat")),
        };
        self.render_setting_row(label, &hint, pills, cx)
    }

    fn render_inline_edit_model_setting_row(
        &self,
        label: &'static str,
        cx: &Context<'_, Self>,
    ) -> Div {
        let hint = if self.config.inline_edit_agent.is_empty() {
            tr!("settings.agents.the_agents_small_fast_model_pick")
        } else {
            tr!("settings.agents.small_fast_model_by_default_a")
        };
        let menu = agent_picker::inline_edit_model_menu(self, cx);
        self.render_setting_row(label, hint, menu, cx)
    }

    fn render_agent_tooltip_length_setting_row(
        &self,
        label: &'static str,
        cx: &Context<'_, Self>,
    ) -> Div {
        let chars = self.config.agent_tooltip_title_chars;
        let steps = div()
            .flex()
            .items_center()
            .gap_1()
            .child(Self::render_step_button(
                "settings-agent-tooltip-chars-dec",
                "−",
                cx,
                |this, _, cx| this.step_agent_tooltip_title_chars(false, cx),
            ))
            .child(
                div()
                    .w(rems(3.25))
                    .flex()
                    .justify_center()
                    .text_xs()
                    .child(chars.to_string()),
            )
            .child(Self::render_step_button(
                "settings-agent-tooltip-chars-inc",
                "+",
                cx,
                |this, _, cx| this.step_agent_tooltip_title_chars(true, cx),
            ));
        self.render_setting_row(
            label,
            tr!("settings.agents.characters_of_a_chat_title_shown"),
            steps,
            cx,
        )
    }

    fn render_agent_chat_tabs_setting_row(
        &self,
        label: &'static str,
        cx: &Context<'_, Self>,
    ) -> Div {
        let compact = self.config.agent_chat_tabs_compact;
        let choices = [
            (
                true,
                "settings-chat-tabs-compact",
                tr!("settings.agents.compact"),
            ),
            (
                false,
                "settings-chat-tabs-expanded",
                tr!("settings.agents.expanded"),
            ),
        ]
        .into_iter()
        .fold(button_group(), |row, (choice, id, label)| {
            row.child(Self::render_pill_choice(
                id,
                label,
                compact == choice,
                cx,
                move |this, _, cx| {
                    if this.config.agent_chat_tabs_compact != choice {
                        this.toggle_agent_chat_tabs_compact(cx);
                        cx.notify();
                    }
                },
            ))
        });
        self.render_setting_row(
            label,
            tr!("settings.agents.compact_keeps_the_agent_docks_chat"),
            choices,
            cx,
        )
    }

    fn render_clock_format_setting_row(&self, label: &'static str, cx: &Context<'_, Self>) -> Div {
        let current = self.config.clock_format;
        let choices = [
            (
                ClockFormat::System,
                "settings-clock-system",
                tr!("settings.shared.system"),
            ),
            (
                ClockFormat::TwelveHour,
                "settings-clock-12h",
                tr!("settings.agents.12_hour"),
            ),
            (
                ClockFormat::TwentyFourHour,
                "settings-clock-24h",
                tr!("settings.agents.24_hour"),
            ),
        ]
        .into_iter()
        .fold(button_group(), |row, (format, id, label)| {
            row.child(Self::render_pill_choice(
                id,
                label,
                current == format,
                cx,
                move |this, _, cx| this.set_clock_format(format, cx),
            ))
        });
        self.render_setting_row(
            label,
            tr!("settings.agents.times_of_archived_agent_chats_system"),
            choices,
            cx,
        )
    }

    fn step_agent_tooltip_title_chars(&mut self, grow: bool, cx: &mut Context<'_, Self>) {
        let current = self.config.agent_tooltip_title_chars;
        let next = if grow {
            current.saturating_add(TOOLTIP_CHARS_STEP)
        } else {
            current.saturating_sub(TOOLTIP_CHARS_STEP)
        };
        self.config.set_agent_tooltip_title_chars(next);
        self.persist_config_async(cx);
        cx.notify();
    }

    fn set_clock_format(&mut self, format: ClockFormat, cx: &mut Context<'_, Self>) {
        self.config.clock_format = format;
        self.persist_config_async(cx);
        cx.notify();
    }

    fn adjust_agent_input_font_size(&mut self, delta: f32, cx: &mut Context<'_, Self>) {
        self.config
            .set_agent_input_font_size(self.config.agent_input_font_size + delta);
        self.persist_config_async(cx);
        cx.notify();
    }

    fn set_planned_messages_enabled(&mut self, enabled: bool, cx: &mut Context<'_, Self>) {
        self.config.planned_messages_enabled = enabled;
        if !enabled {
            self.clear_agent_schedule_picker(cx);
        }
        self.persist_config_async(cx);
        self.set_info(if enabled {
            tr!("settings.agents.planned_messages_on")
        } else {
            tr!("settings.agents.planned_messages_off")
        });
        cx.notify();
    }

    pub(crate) fn render_builtin_mcp(&self, query: &str, cx: &Context<'_, Self>) -> Option<Div> {
        let mut section = SettingsSection::new(
            tr_key!("settings.agents.built_in_server"),
            query,
            &["model context protocol"],
        );
        section.row(
            tr_key!("settings.agents.let_agents_see_the_editor_and"),
            &["active agents", "editor state", "diagnostics", "parallel"],
            |label| self.render_cresoedit_mcp_server_setting_row(label, cx),
        );
        section.finish(cx.theme().muted_foreground)
    }

    fn render_cresoedit_mcp_server_setting_row(
        &self,
        label: &'static str,
        cx: &Context<'_, Self>,
    ) -> Div {
        let enabled = self.config.cresoedit_mcp_server;
        let switch = Switch::new("settings-cresoedit-mcp-server")
            .small()
            .checked(enabled)
            .accessibility_label(String::from(tr!(
                "settings.agents.let_agents_see_the_editor_and"
            )))
            .tooltip(tr!("settings.agents.expose_a_read_only_local_mcp"))
            .on_change(cx.listener(|this, enabled, _, cx| {
                this.set_cresoedit_mcp_server(*enabled, cx);
            }));
        self.render_setting_row(
            label,
            tr!("settings.agents.read_only_local_mcp_server_showing"),
            switch,
            cx,
        )
    }

    fn set_cresoedit_mcp_server(&mut self, enabled: bool, cx: &mut Context<'_, Self>) {
        if self.config.cresoedit_mcp_server == enabled {
            return;
        }
        self.config.cresoedit_mcp_server = enabled;
        self.persist_config_async(cx);
        self.set_info(if enabled {
            tr!("settings.agents.cresoedit_mcp_server_on_new_chats")
        } else {
            tr!("settings.agents.cresoedit_mcp_server_off")
        });
        cx.notify();
    }

    fn set_continue_after_usage_limit(&mut self, enabled: bool, cx: &mut Context<'_, Self>) {
        if self.config.continue_after_usage_limit == enabled {
            return;
        }
        self.config.continue_after_usage_limit = enabled;
        if !enabled {
            crate::agent_registry::AgentRegistry::cancel_all_usage_limit_continues(cx);
        }
        self.persist_config_async(cx);
        self.set_info(if enabled {
            tr!("settings.agents.continue_after_usage_limit_on")
        } else {
            tr!("settings.agents.continue_after_usage_limit_off")
        });
        cx.notify();
    }

    pub(crate) fn render_github_settings(
        &self,
        query: &str,
        cx: &Context<'_, Self>,
    ) -> Option<Div> {
        let mut section = SettingsSection::new(
            "GitHub",
            query,
            &["gh", "github cli", "pull request", "pr", "review"],
        );
        section.row(
            tr_key!("settings.agents.github_cli"),
            &["gh", "install", "sign in", "auth login"],
            |label| self.render_gh_cli_row(label, cx),
        );
        section.row(
            tr_key!("settings.shared.post_agent_reviews_to_github"),
            &["review", "comment", "pull request"],
            |label| {
                let enabled = self.config.github_post_agent_reviews;
                let switch = Switch::new("settings-github-post-reviews")
                    .small()
                    .checked(enabled)
                    .accessibility_label(String::from(label))
                    .on_change(cx.listener(|this, enabled, _, cx| {
                        this.set_github_post_agent_reviews(*enabled, cx);
                    }));
                self.render_setting_row(
                    label,
                    tr!("settings.agents.a_pr_review_by_an_agent"),
                    switch,
                    cx,
                )
            },
        );
        section.finish(cx.theme().muted_foreground)
    }

    fn render_gh_cli_row(&self, label: &'static str, cx: &Context<'_, Self>) -> Div {
        let status = SharedGhStatus::cached(cx);
        let description = status.map_or_else(
            || String::from(tr!("settings.agents.used_for_pull_requests_and_creso")),
            GhStatus::describe,
        );
        let mut controls = button_group();
        match status {
            Some(GhStatus::Missing) => {
                controls = controls.child(
                    Button::new("settings-gh-install")
                        .xsmall()
                        .primary()
                        .label(tr!("settings.shared.install"))
                        .on_click(cx.listener(|_, _, window, cx| {
                            crate::workspace::pull_requests::install_gh_cli(window, cx);
                        })),
                );
            }
            Some(GhStatus::SignedOut { .. }) => {
                controls = controls.child(
                    Button::new("settings-gh-login")
                        .xsmall()
                        .primary()
                        .label(tr!("settings.agents.sign_in"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            crate::workspace::pull_requests::run_gh_auth_login(this, window, cx);
                        })),
                );
            }
            Some(GhStatus::Ready { .. }) | None => {}
        }
        controls = controls.child(
            Button::new("settings-gh-check")
                .xsmall()
                .ghost()
                .label(tr!("settings.agents.check"))
                .on_click(cx.listener(|_, _, _, cx| {
                    SharedGhStatus::refresh(cx).detach();
                })),
        );
        self.render_setting_row(label, description, controls, cx)
    }

    fn set_github_post_agent_reviews(&mut self, enabled: bool, cx: &mut Context<'_, Self>) {
        if self.config.github_post_agent_reviews == enabled {
            return;
        }
        self.config.github_post_agent_reviews = enabled;
        self.persist_config_async(cx);
        cx.notify();
    }
}
