use super::controls::button_group;
use super::section::SettingsSection;
use super::{
    agent_picker, agent_priority, agents_alone, ai_workspace, chat_tips, handoff_files,
    import_chats, message_times,
};
use crate::actions::shortcut_text;
use crate::workspace::CresoWorkspace;
use creso_chats_client::protocol::Command;
use creso_core::ClockFormat;
use creso_github::GhStatus;
use creso_kit::component::button::{Button, ButtonVariants};
use creso_ui_agents::chats;
use creso_ui_shared::gh_status::SharedGhStatus;

/// Characters added or removed per click on the chat tooltip length stepper.
const TOOLTIP_CHARS_STEP: usize = 8;
use creso_kit::component::{ActiveTheme, Sizable, switch::Switch};
use creso_kit::{Context, Div, ParentElement};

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
        section.row(
            tr_key!("settings.shared.suggest_next_message"),
            &[
                "suggestion",
                "suggest",
                "next message",
                "tab",
                "autocomplete",
                "predict",
            ],
            |label| self.render_agent_prompt_suggestions_setting_row(label, cx),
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
        section.row(import_chats::LABEL, import_chats::KEYWORDS, |label| {
            import_chats::render_import_chats_setting_row(self, label, cx)
        });
        section.row(agent_priority::LABEL, agent_priority::KEYWORDS, |label| {
            agent_priority::render_agent_priority_setting_row(self, label, cx)
        });
        // On Windows the agents end with the editor.
        if cfg!(unix) {
            section.row(agents_alone::QUIT.0, agents_alone::QUIT.1, |label| {
                agents_alone::render_quit_row(self, label, cx)
            });
            section.row(agents_alone::NOTIFY.0, agents_alone::NOTIFY.1, |label| {
                agents_alone::render_notify_row(self, label, cx)
            });
        }
        let automation = section.finish(muted);
        super::section::settings_page([
            chat,
            ai_workspace::render_section(self, query, cx),
            automation,
            self.render_model_preferences(query, cx),
        ])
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
        self.render_switch_row(
            label,
            tr!("settings.agents.schedule_agent_prompts_for_a_later"),
            Switch::new("settings-planned-messages")
                .checked(enabled)
                .tooltip(tr!("settings.agents.show_a_clock_in_the_agent")),
            cx,
            |this, enabled, cx| {
                this.set_planned_messages_enabled(enabled, cx);
            },
        )
    }

    fn render_continue_after_usage_limit_setting_row(
        &self,
        label: &'static str,
        cx: &Context<'_, Self>,
    ) -> Div {
        let enabled = self.config.continue_after_usage_limit;
        self.render_switch_row(
            label,
            tr!("settings.agents.wait_for_a_known_quota_reset"),
            Switch::new("settings-continue-after-usage-limit")
                .checked(enabled)
                .tooltip(tr!("settings.agents.wait_until_a_known_quota_reset")),
            cx,
            |this, enabled, cx| {
                this.set_continue_after_usage_limit(enabled, cx);
            },
        )
    }

    fn render_agent_file_mentions_setting_row(
        &self,
        label: &'static str,
        cx: &Context<'_, Self>,
    ) -> Div {
        self.render_switch_row(
            label,
            tr!("settings.agents.attach_project_files_and_folders_by"),
            Switch::new("settings-agent-file-mentions")
                .checked(self.config.agent_file_mentions)
                .tooltip(tr!("settings.agents.typing_in_the_agent_composer_lists")),
            cx,
            |this, enabled, cx| {
                this.config.agent_file_mentions = enabled;
                this.persist_switch(
                    enabled,
                    tr!("settings.agents.file_menu_on_on"),
                    tr!("settings.agents.file_menu_on_off"),
                    cx,
                );
            },
        )
    }

    fn render_agent_prompt_suggestions_setting_row(
        &self,
        label: &'static str,
        cx: &Context<'_, Self>,
    ) -> Div {
        self.render_switch_row(
            label,
            tr!("settings.agents.suggest_next_message_description"),
            Switch::new("settings-agent-prompt-suggestions")
                .checked(self.config.agent_prompt_suggestions)
                .tooltip(tr!("settings.agents.suggest_next_message_tooltip")),
            cx,
            |this, enabled, cx| {
                this.config.agent_prompt_suggestions = enabled;
                this.persist_switch(
                    enabled,
                    tr!("settings.agents.suggest_next_message_on"),
                    tr!("settings.agents.suggest_next_message_off"),
                    cx,
                );
            },
        )
    }

    fn render_agent_input_font_setting_row(
        &self,
        label: &'static str,
        cx: &Context<'_, Self>,
    ) -> Div {
        let font_size = self.config.agent_input_font_size;
        let steps = Self::render_stepper(
            (
                "settings-agent-input-font-dec",
                "settings-agent-input-font-inc",
            ),
            3.25,
            tr!(
                "settings.agents.px",
                font_size = format_args!("{font_size:.0}")
            ),
            cx,
            |ws, up, _, cx| ws.adjust_agent_input_font_size(if up { 1.0 } else { -1.0 }, cx),
        );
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
        let enabled = self.chat().agent_state(cx).profiles.codex_network_access;
        self.render_switch_row(
            label,
            tr!("settings.agents.allow_git_push_crates_io_and"),
            Switch::new("settings-codex-network")
                .checked(enabled)
                .tooltip(tr!("settings.agents.lets_codex_resolve_hosts_and_push")),
            cx,
            |this, enabled, cx| {
                this.with_chat(cx, |chat, cx| chat.set_codex_network_access(enabled, cx));
            },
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
        let hint = match (
            current.is_empty(),
            self.chat().resolve_commit_message_provider(cx),
        ) {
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
                    chats::load_models(provider, cx);
                }
                this.persist_config_async(cx);
                cx.notify();
            },
            cx,
        );
        let resolved = self.chat().resolve_oneshot_provider(current, cx);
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
        let steps = Self::render_stepper(
            (
                "settings-agent-tooltip-chars-dec",
                "settings-agent-tooltip-chars-inc",
            ),
            3.25,
            chars.to_string(),
            cx,
            |ws, up, _, cx| ws.step_agent_tooltip_title_chars(up, cx),
        );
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
        let choices = Self::render_choices(
            self.config.agent_chat_tabs_compact,
            [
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
            ],
            cx,
            |ws, compact, cx| {
                if ws.config.agent_chat_tabs_compact != compact {
                    ws.with_chat(cx, creso_ui_chat::Chat::toggle_agent_chat_tabs_compact);
                    cx.notify();
                }
            },
        );
        self.render_setting_row(
            label,
            tr!("settings.agents.compact_keeps_the_agent_docks_chat"),
            choices,
            cx,
        )
    }

    fn render_clock_format_setting_row(&self, label: &'static str, cx: &Context<'_, Self>) -> Div {
        let choices = Self::render_choices(
            self.config.clock_format,
            [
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
            ],
            cx,
            Self::set_clock_format,
        );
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
            self.with_chat(cx, |chat, cx| chat.clear_agent_schedule_picker(cx));
        }
        self.persist_switch(
            enabled,
            tr!("settings.agents.planned_messages_on"),
            tr!("settings.agents.planned_messages_off"),
            cx,
        );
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
        self.render_switch_row(
            label,
            tr!("settings.agents.read_only_local_mcp_server_showing"),
            Switch::new("settings-cresoedit-mcp-server")
                .checked(enabled)
                .tooltip(tr!("settings.agents.expose_a_read_only_local_mcp")),
            cx,
            |this, enabled, cx| {
                this.set_cresoedit_mcp_server(enabled, cx);
            },
        )
    }

    fn set_cresoedit_mcp_server(&mut self, enabled: bool, cx: &mut Context<'_, Self>) {
        if self.config.cresoedit_mcp_server == enabled {
            return;
        }
        self.config.cresoedit_mcp_server = enabled;
        self.persist_switch(
            enabled,
            tr!("settings.agents.cresoedit_mcp_server_on_new_chats"),
            tr!("settings.agents.cresoedit_mcp_server_off"),
            cx,
        );
    }

    fn set_continue_after_usage_limit(&mut self, enabled: bool, cx: &mut Context<'_, Self>) {
        if self.config.continue_after_usage_limit == enabled {
            return;
        }
        self.config.continue_after_usage_limit = enabled;
        if !enabled {
            chats::tell(Command::CancelLimitWaits, cx);
        }
        self.persist_switch(
            enabled,
            tr!("settings.agents.continue_after_usage_limit_on"),
            tr!("settings.agents.continue_after_usage_limit_off"),
            cx,
        );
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
                self.render_switch_row(
                    label,
                    tr!("settings.agents.a_pr_review_by_an_agent"),
                    Switch::new("settings-github-post-reviews").checked(enabled),
                    cx,
                    |this, enabled, cx| {
                        this.set_github_post_agent_reviews(enabled, cx);
                    },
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
