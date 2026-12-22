use super::section::SettingsSection;
use super::{agent_picker, handoff_files, message_times, routines};
use crate::actions::shortcut_text;
use crate::pilot::PilotHub;
use crate::workspace::CresoWorkspace;
use creso_core::ClockFormat;
use creso_github::GhStatus;
use creso_ui_shared::gh_status::SharedGhStatus;
use gpui_kit::component::Disableable as _;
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
        let mut section = SettingsSection::new("Chat", query, &["preferences"]);
        section.row(
            "Chat input font size",
            &["agent input font size", "composer"],
            |label| self.render_agent_input_font_setting_row(label, cx),
        );
        section.row(
            "Chat tooltip length",
            &["tooltip", "hover", "title", "characters", "truncate"],
            |label| self.render_agent_tooltip_length_setting_row(label, cx),
        );
        section.row(
            "Chat tabs",
            &[
                "tabs", "compact", "expanded", "one row", "scroll", "wrap", "dock",
            ],
            |label| self.render_agent_chat_tabs_setting_row(label, cx),
        );
        section.row(
            "Clock format",
            &["time", "12 hour", "24 hour", "am pm", "archive", "date"],
            |label| self.render_clock_format_setting_row(label, cx),
        );
        section.row(message_times::LABEL, message_times::KEYWORDS, |label| {
            message_times::render_message_times_setting_row(self, label, cx)
        });
        section.row(
            "File menu on @",
            &[
                "mention", "attach", "files", "folders", "at sign", "composer",
            ],
            |label| self.render_agent_file_mentions_setting_row(label, cx),
        );
        let muted = cx.theme().muted_foreground;
        let chat = section.finish(muted);
        let mut section = SettingsSection::new("Automation", query, &["preferences"]);
        section.row(
            "Planned messages",
            &["schedule", "send later", "clock", "planned"],
            |label| self.render_planned_messages_setting_row(label, cx),
        );
        section.row(
            "Continue after usage limit",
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
            "Routines",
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
        let mut section = SettingsSection::new("Models and agents", query, &["preferences"]);
        section.row(
            "Commit message agent",
            &["git commit", "generate commit message"],
            |label| self.render_commit_message_agent_setting_row(label, cx),
        );
        section.row(
            "Inline edit agent",
            &["edit with agent", "selection", "inline", "rewrite"],
            |label| self.render_inline_edit_agent_setting_row(label, cx),
        );
        section.row(
            "Inline edit model",
            &["edit with agent", "selection", "inline", "fast model"],
            |label| self.render_inline_edit_model_setting_row(label, cx),
        );
        super::section::settings_page([chat, automation, section.finish(muted)])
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
            .accessibility_label(String::from("Planned messages"))
            .tooltip(
                "Show a clock in the agent composer to schedule prompts for later while CresoEdit is open.",
            )
            .on_change(cx.listener(|this, enabled, _, cx| {
                this.set_planned_messages_enabled(*enabled, cx);
            }));
        self.render_setting_row(
            label,
            "Schedule agent prompts for a later time (on by default)",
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
            .accessibility_label(String::from("Continue after usage limit"))
            .tooltip("Wait until a known quota reset time and send `continue` in the same chat.")
            .on_change(cx.listener(|this, enabled, _, cx| {
                this.set_continue_after_usage_limit(*enabled, cx);
            }));
        self.render_setting_row(
            label,
            "Wait for a known quota reset and send continue in the same chat (on by default)",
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
            .accessibility_label(String::from("File menu on @"))
            .tooltip("Typing @ in the agent composer lists project files and folders to attach.")
            .on_change(cx.listener(|this, enabled, _, cx| {
                this.config.agent_file_mentions = *enabled;
                this.persist_config_async(cx);
                this.set_info(if *enabled {
                    "File menu on @: On"
                } else {
                    "File menu on @: Off"
                });
                cx.notify();
            }));
        self.render_setting_row(
            label,
            "Attach project files and folders by typing @ (on by default)",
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
                    .child(format!("{font_size:.0} px")),
            )
            .child(Self::render_step_button(
                "settings-agent-input-font-inc",
                "+",
                cx,
                |this, _, cx| this.adjust_agent_input_font_size(1.0, cx),
            ));
        self.render_setting_row(label, "Text in the chat composer", steps, cx)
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
            .accessibility_label(String::from("Allow Codex network access"))
            .tooltip(
                "Lets Codex resolve hosts and push/pull over the network inside its workspace sandbox.",
            )
            .on_change(cx.listener(|this, enabled, _, cx| {
                this.set_codex_network_access(*enabled, cx);
            }));
        self.render_setting_row(
            label,
            "Allow git push, crates.io, and other network tools in the Codex sandbox (on by default)",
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
            (true, Some(provider)) => format!("Uses {} automatically", provider.display_name()),
            (true, None) => String::from("Install an agent CLI to enable AI commit messages"),
            (false, _) => String::from("Runs in the background — no chat tab opened"),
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
            (true, Some(provider)) => format!(
                "Edit with Agent ({}) uses {} automatically",
                shortcut_text("{edit_with_agent}"),
                provider.display_name()
            ),
            (true, None) => String::from("Install an agent CLI to use Edit with Agent"),
            (false, _) => String::from("Runs in the background — no chat tab opened"),
        };
        self.render_setting_row(label, &hint, pills, cx)
    }

    fn render_inline_edit_model_setting_row(
        &self,
        label: &'static str,
        cx: &Context<'_, Self>,
    ) -> Div {
        let hint = if self.config.inline_edit_agent.is_empty() {
            "The agent's small fast model. Pick an Inline edit agent to choose another model"
        } else {
            "Small fast model by default; a larger model gives better edits but takes longer"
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
            "Characters of a chat title shown when hovering a chat tab",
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
            (true, "settings-chat-tabs-compact", "Compact"),
            (false, "settings-chat-tabs-expanded", "Expanded"),
        ]
        .into_iter()
        .fold(
            div().flex().flex_row().gap_1(),
            |row, (choice, id, label)| {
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
            },
        );
        self.render_setting_row(
            label,
            "Compact keeps the Agent Dock's chat tabs on one row that scrolls sideways",
            choices,
            cx,
        )
    }

    fn render_clock_format_setting_row(&self, label: &'static str, cx: &Context<'_, Self>) -> Div {
        let current = self.config.clock_format;
        let choices = [
            (ClockFormat::System, "settings-clock-system", "System"),
            (ClockFormat::TwelveHour, "settings-clock-12h", "12-hour"),
            (ClockFormat::TwentyFourHour, "settings-clock-24h", "24-hour"),
        ]
        .into_iter()
        .fold(
            div().flex().flex_row().gap_1(),
            |row, (format, id, label)| {
                row.child(Self::render_pill_choice(
                    id,
                    label,
                    current == format,
                    cx,
                    move |this, _, cx| this.set_clock_format(format, cx),
                ))
            },
        );
        self.render_setting_row(
            label,
            "Times of archived agent chats; System follows your OS time format",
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
            "Planned messages: On"
        } else {
            "Planned messages: Off"
        });
        cx.notify();
    }

    pub(crate) fn render_builtin_mcp(&self, query: &str, cx: &Context<'_, Self>) -> Option<Div> {
        let mut section =
            SettingsSection::new("Built-in server", query, &["model context protocol"]);
        section.row(
            "Let agents see the editor and other agents (CresoEdit MCP server)",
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
            .accessibility_label(String::from(
                "Let agents see the editor and other agents (CresoEdit MCP server)",
            ))
            .tooltip(
                "Expose a read-only local MCP server so agent chats can inspect the active file, diagnostics, and other active agents in the same repository, and look up CresoEdit's documentation.",
            )
            .on_change(cx.listener(|this, enabled, _, cx| {
                this.set_cresoedit_mcp_server(*enabled, cx);
            }));
        self.render_setting_row(
            label,
            "Read-only local MCP server showing active agents, editor state, diagnostics, and CresoEdit's documentation to new chats (on by default)",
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
            "CresoEdit MCP server: On (new chats will attach to it)"
        } else {
            "CresoEdit MCP server: Off"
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
            "Continue after usage limit: On"
        } else {
            "Continue after usage limit: Off"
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
            "GitHub CLI",
            &["gh", "install", "sign in", "auth login"],
            |label| self.render_gh_cli_row(label, cx),
        );
        section.row(
            "Post agent reviews to GitHub",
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
                    "A PR review by an agent posts its findings to the pull request (on by default). Off keeps them in the chat.",
                    switch,
                    cx,
                )
            },
        );
        section.row(
            "Creso Pilot",
            &[
                "pilot",
                "queue",
                "issues",
                "full auto",
                "notifications",
                "agent:ready",
            ],
            |label| self.render_pilot_settings_row(label, cx),
        );
        section.finish(cx.theme().muted_foreground)
    }

    /// Summary of this project's Pilot settings with quick toggles; the full form lives in the
    /// Pilot view.
    fn render_pilot_settings_row(&self, label: &'static str, cx: &Context<'_, Self>) -> Div {
        let project = self.bound_agent_cwd(cx);
        let pilot = PilotHub::get(&project, cx);
        let settings = pilot
            .as_ref()
            .and_then(|pilot| pilot.read(cx).settings().cloned());
        let description = settings.as_ref().map_or_else(
            || {
                String::from(
                    "Works through this project's agent-ready issues. Open it to set it up.",
                )
            },
            |s| {
                format!(
                    "{} provider(s) · label {} · {}",
                    s.providers.len(),
                    s.pickup_label(),
                    s.finish.label()
                )
            },
        );
        let mut controls = div().flex().flex_row().items_center().gap_1();
        if let (Some(pilot), Some(settings)) = (pilot, settings) {
            let notify_pilot = pilot.clone();
            controls = controls
                .child(
                    Switch::new("settings-pilot-notifications")
                        .small()
                        .checked(settings.notifications)
                        .disabled(!creso_pilot::DESKTOP_NOTIFICATIONS)
                        .tooltip("Desktop notifications for the Pilot")
                        .on_change(move |on: &bool, _, cx| {
                            let on = *on;
                            notify_pilot.update(cx, |pilot, cx| {
                                pilot.update_settings(|s| s.notifications = on, cx);
                            });
                        }),
                )
                .child(
                    Button::new("settings-pilot-revoke")
                        .xsmall()
                        .ghost()
                        .label("Revoke full-auto")
                        .disabled(!settings.full_auto_confirmed)
                        .on_click(move |_, _, cx| {
                            pilot.update(cx, |pilot, cx| {
                                pilot.update_settings(|s| s.full_auto_confirmed = false, cx);
                            });
                        }),
                );
        }
        controls = controls.child(
            Button::new("settings-pilot-open")
                .xsmall()
                .ghost()
                .label("Open Pilot…")
                .on_click(cx.listener(|this, _, window, cx| {
                    this.dismiss_modal(window, cx);
                    crate::workspace::pull_requests::open_pilot_view(this, window, cx);
                })),
        );
        self.render_setting_row(label, description, controls, cx)
    }

    fn render_gh_cli_row(&self, label: &'static str, cx: &Context<'_, Self>) -> Div {
        let status = SharedGhStatus::cached(cx);
        let description = status.map_or_else(
            || String::from("Used for pull requests and Creso Pilot. Not checked yet."),
            GhStatus::describe,
        );
        let mut controls = div().flex().flex_row().gap_1();
        match status {
            Some(GhStatus::Missing) => {
                controls = controls.child(
                    Button::new("settings-gh-install")
                        .xsmall()
                        .primary()
                        .label("Install…")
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
                        .label("Sign in…")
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
                .label("Check")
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
