use super::section::SettingsSection;
use crate::agent_panel::provider_icon;
use crate::workspace::CresoWorkspace;
use creso_agents::ALL_PROVIDERS;
use creso_core::ClockFormat;

/// Characters added or removed per click on the chat tooltip length stepper.
const TOOLTIP_CHARS_STEP: usize = 8;
use gpui_kit::component::{ActiveTheme, Sizable, switch::Switch, tooltip::Tooltip};
use gpui_kit::{
    Context, Div, InteractiveElement, ParentElement, StatefulInteractiveElement, Styled, div, rems,
};

impl CresoWorkspace {
    pub(crate) fn render_agent_preferences(
        &self,
        query: &str,
        cx: &Context<'_, Self>,
    ) -> Option<Div> {
        let mut section = SettingsSection::new("Preferences", query, &[]);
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
            "Clock format",
            &["time", "12 hour", "24 hour", "am pm", "archive", "date"],
            |label| self.render_clock_format_setting_row(label, cx),
        );
        section.row(
            "Planned messages",
            &["schedule", "send later", "clock", "planned"],
            |label| self.render_planned_messages_setting_row(label, cx),
        );
        section.row(
            "Commit message agent",
            &["git commit", "generate commit message"],
            |label| self.render_commit_message_agent_setting_row(label, cx),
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
        let auto_active = current.is_empty();
        let resolved = self.resolve_commit_message_provider(cx);

        let theme = cx.theme();
        let active_surface = theme.primary;
        let active_text = theme.primary_foreground;
        let idle_surface = theme.secondary;
        let idle_text = theme.secondary_foreground;
        let hover_surface = theme.secondary_hover;
        // Match Auto text pills and icon pills to one shared size.
        let pill_min_h = rems(1.875);
        let pill_min_w = rems(2.5);

        let mut pills = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap_1()
            .items_center()
            .child(
                div()
                    .id("settings-commit-agent-auto")
                    .flex()
                    .items_center()
                    .justify_center()
                    .px_2p5()
                    .min_h(pill_min_h)
                    .min_w(pill_min_w)
                    .rounded_sm()
                    .cursor_pointer()
                    .text_xs()
                    .bg(if auto_active {
                        active_surface
                    } else {
                        idle_surface
                    })
                    .text_color(if auto_active { active_text } else { idle_text })
                    .hover(move |s| {
                        s.bg(if auto_active {
                            active_surface
                        } else {
                            hover_surface
                        })
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.config.commit_message_agent.clear();
                        this.persist_config_async(cx);
                        cx.notify();
                    }))
                    .child("Auto"),
            );

        for (index, provider) in ALL_PROVIDERS.into_iter().enumerate() {
            if !self.agent_state(cx).profiles.is_provider_enabled(provider) {
                continue;
            }
            let installed = self.is_cli_installed(provider, cx);
            if !installed {
                continue;
            }
            let id = provider.as_str();
            let active = current == id;
            let tooltip = provider.display_name();
            pills = pills.child(
                div()
                    .id(("settings-commit-agent", index))
                    .flex()
                    .items_center()
                    .justify_center()
                    .px_2p5()
                    .min_h(pill_min_h)
                    .min_w(pill_min_w)
                    .rounded_sm()
                    .cursor_pointer()
                    .bg(if active { active_surface } else { idle_surface })
                    .hover(move |s| {
                        s.bg(if active {
                            active_surface
                        } else {
                            hover_surface
                        })
                    })
                    .tooltip(move |window, cx| Tooltip::new(tooltip).build(window, cx))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.config.commit_message_agent = String::from(id);
                        this.persist_config_async(cx);
                        cx.notify();
                    }))
                    .child(provider_icon(provider)),
            );
        }

        let hint = match (auto_active, resolved) {
            (true, Some(provider)) => format!("Uses {} automatically", provider.display_name()),
            (true, None) => String::from("Install an agent CLI to enable AI commit messages"),
            (false, _) => String::from("Runs in the background — no chat tab opened"),
        };

        self.render_setting_row(label, &hint, pills, cx)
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
}
