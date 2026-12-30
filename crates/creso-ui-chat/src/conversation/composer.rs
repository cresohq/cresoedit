use super::attachments::{inline_token_icons, render_attachment_chip, render_inline_token};
use super::chip_preview_dialog::composer_token_click;
use super::dormant_options::{composer_fallback_options, option_button_label};
use super::option_controls::{compact_choice_label, option_icon};
use crate::AgentPanelView;
use crate::AgentSessionRef;
use crate::file_picker::with_file_menu;
use crate::{Chat, ChatHandle, ChatRenderContext};
use creso_agents::claude_mode::is_claude_mode_option;
use creso_agents::{AgentRunState, ConfigOption};
use creso_chats_client::copy::ChatKey;
use creso_chats_client::protocol::ChatAction;
use creso_kit::assets::IconName as LucideIcon;
use creso_kit::component::{
    ActiveTheme, Disableable, Icon, Selectable, Sizable,
    button::{Button, ButtonVariants},
    input::{Enter, Escape, IndentInline, Input, MoveDown, MoveUp, Paste, Textarea, TextareaState},
    menu::{DropdownMenu, PopupMenuItem},
    tooltip::Tooltip,
};
use creso_kit::{
    Context, Div, Entity, InteractiveElement, IntoElement, MouseButton, ParentElement,
    StatefulInteractiveElement, Styled, div, linear_color_stop, linear_gradient,
    prelude::FluentBuilder as _, px, rems,
};
use creso_ui_shared::actions::{AGENT_COMPOSER_CONTEXT, SteerAgentPrompt};

/// Options with more choices than this threshold open the searchable & scrollable overlay picker.
const SEARCHABLE_PICKER_THRESHOLD: usize = 6;

impl AgentPanelView {
    pub(super) fn render_session_composer(
        &self,
        session: AgentSessionRef<'_>,
        cx: &Context<'_, Self>,
    ) -> Div {
        let theme = cx.theme();
        let controls = if self.speech_ui.status.is_active() {
            self.render_recording_bar(cx)
                .child(self.render_send_button(session))
                .children(self.render_stop_turn_button(session))
        } else {
            let controls_right = div()
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .child(self.render_dictation_controls(cx));
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_1()
                .child(self.render_composer_left_controls(session, cx))
                .child(
                    controls_right
                        .child(self.render_send_button(session))
                        .children(self.render_stop_turn_button(session)),
                )
        };

        div()
            .flex()
            .flex_col()
            .gap_1p5()
            .p_2()
            .rounded_lg()
            .bg(theme.tab_bar)
            .border_1()
            .border_color(theme.border)
            .children(self.render_context_chips_row(session, cx))
            .children(self.render_skill_picker(cx))
            .child(self.render_prompt_field(session, cx))
            .children(self.state.skill_command_error.as_ref().map(|message| {
                div()
                    .text_xs()
                    .text_color(theme.danger)
                    .child(message.clone())
            }))
            .children(self.render_composer_schedule_editor(cx))
            .child(controls)
    }

    fn render_send_button(&self, session: AgentSessionRef<'_>) -> Button {
        let chat_key = session.state.chat_key;
        let queues_behind_another_prompt = session.state.run_state.is_busy()
            && (session.state.run_state != AgentRunState::Connecting
                || !session.state.prompt_queue.is_empty());
        let tooltip = if self.speech_ui.status.is_active() {
            tr!("agents.composer.stop_transcribe_and_send")
        } else if self.state.schedule_picker.is_some() {
            tr!("agents.composer.schedule_prompt_enter")
        } else if queues_behind_another_prompt {
            tr!("agents.composer.queue_prompt_enter")
        } else {
            tr!("agents.composer.send_prompt_enter")
        };
        Button::new(("agent-send-queue-btn", chat_key.number()))
            .xsmall()
            .icon(Icon::new(LucideIcon::ArrowUp).xsmall())
            .disabled(session.state.send_blocked())
            .tooltip(tooltip)
            .on_click(self.workspace_listener(move |this, _, window, cx| {
                if !this.handle_skill_enter(false, window, cx) {
                    this.send_agent_prompt(chat_key, false, window, cx);
                }
            }))
    }

    /// Stops the running turn, or the automatic continue that waits for a usage limit.
    fn render_stop_turn_button(&self, session: AgentSessionRef<'_>) -> Option<Button> {
        let chat_key = session.state.chat_key;
        let is_busy = session.state.run_state.is_busy();
        (is_busy || session.state.usage_limit_continue.is_some()).then(|| {
            Button::new(("agent-stop-turn-btn", chat_key.number()))
                .xsmall()
                .icon(Icon::new(LucideIcon::Square).xsmall())
                .tooltip(if is_busy {
                    tr!("agents.composer.stop_turn")
                } else {
                    tr!("agents.composer.cancel_automatic_continue")
                })
                .on_click(self.workspace_listener(move |_, _, _, cx| {
                    Chat::cancel_agent_turn(chat_key, cx);
                }))
        })
    }

    fn render_composer_left_controls(
        &self,
        session: AgentSessionRef<'_>,
        cx: &Context<'_, Self>,
    ) -> Div {
        let chat_key = session.state.chat_key;
        let mut controls = div().flex().flex_row().flex_wrap().items_center().gap_1();
        let fallback_options = composer_fallback_options(session.state, &self.state, cx);
        let config_options = fallback_options
            .as_deref()
            .unwrap_or(&session.state.config_options);
        let provider = session.state.provider;
        for (opt_idx, opt) in config_options.iter().enumerate() {
            // Claude's own mode follows the approval dropdown, which also offers plan mode.
            // Effort stands next to that dropdown in the row above the prompt.
            if !is_claude_mode_option(provider, opt) && !opt.is_thought_option() {
                controls =
                    controls.child(self.render_config_option_control(chat_key, opt_idx, opt));
            }
        }
        controls
    }

    fn render_composer_schedule_editor(&self, cx: &Context<'_, Self>) -> Option<Div> {
        if !self.plans_messages(cx) {
            return None;
        }
        let picker = self.state.schedule_picker.as_ref()?;
        let theme = cx.theme();
        let preview = self.composer_schedule_send_at(cx).map_or_else(
            || String::from(tr!("agents.composer.enter_a_valid_time")),
            |send_at| crate::schedule::format_send_at(send_at, &jiff::ZonedDateTime::now()),
        );
        Some(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_1()
                .px_1p5()
                .py_0p5()
                .rounded_md()
                .bg(theme.secondary.opacity(0.55))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1()
                        .child(
                            Icon::new(LucideIcon::Clock)
                                .xsmall()
                                .text_color(theme.muted_foreground),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(tr!("agents.composer.send_at")),
                        )
                        .child(self.render_schedule_time_field(&picker.hour_input, true, cx))
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(":"),
                        )
                        .child(self.render_schedule_time_field(&picker.minute_input, false, cx))
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(preview),
                        ),
                )
                .child(
                    Button::new("agent-schedule-clear")
                        .xsmall()
                        .ghost()
                        .label(tr!("agents.shared.clear"))
                        .tooltip(tr!("agents.composer.send_immediately_instead"))
                        .on_click(self.workspace_listener(|this, _, _, cx| {
                            this.clear_agent_schedule_picker(cx);
                        })),
                ),
        )
    }

    fn render_schedule_time_field(
        &self,
        input: &Entity<creso_kit::component::input::InputState>,
        is_hour: bool,
        cx: &Context<'_, Self>,
    ) -> Div {
        let theme = cx.theme();
        div()
            .w(rems(2.4))
            .rounded_sm()
            .border_1()
            .border_color(theme.border)
            .bg(theme.background.opacity(0.8))
            .px_1()
            .capture_action(
                self.workspace_listener(move |this, _: &MoveUp, window, cx| {
                    this.nudge_agent_schedule_component(is_hour, 1, window, cx);
                    cx.stop_propagation();
                }),
            )
            .capture_action(
                self.workspace_listener(move |this, _: &MoveDown, window, cx| {
                    this.nudge_agent_schedule_component(is_hour, -1, window, cx);
                    cx.stop_propagation();
                }),
            )
            .child(Input::new(input).appearance(false).xsmall())
    }

    fn render_schedule_clock_button(&self, chat_key: ChatKey) -> impl IntoElement {
        let active = self.state.schedule_picker.is_some();
        Button::new(("agent-schedule-clock", chat_key.number()))
            .xsmall()
            .ghost()
            .icon(Icon::new(LucideIcon::Clock).xsmall())
            .selected(active)
            .tooltip(if active {
                tr!("agents.composer.close_schedule_time")
            } else {
                tr!("agents.composer.plan_message_for_later")
            })
            .on_click(self.workspace_listener(|this, _, window, cx| {
                this.toggle_agent_schedule_picker(window, cx);
            }))
    }

    fn composer_schedule_send_at(&self, cx: &Context<'_, Self>) -> Option<std::time::SystemTime> {
        let picker = self.state.schedule_picker.as_ref()?;
        let hour = crate::schedule::parse_hour(&picker.hour_input.read(cx).value())?;
        let minute = crate::schedule::parse_minute(&picker.minute_input.read(cx).value())?;
        crate::schedule::resolve_send_at(&jiff::ZonedDateTime::now(), hour, minute)
    }

    fn render_prompt_field(&self, session: AgentSessionRef<'_>, cx: &Context<'_, Self>) -> Div {
        let chat_key = session.state.chat_key;
        let suggestion_shown = self.visible_prompt_suggestion(session.state).is_some();
        let token_icons = inline_token_icons(&self.state.inline_attachments);
        let textarea = self
            .agent_textarea(&self.state.prompt_input)
            .token(move |token, _, _| render_inline_token(token, &token_icons))
            .on_token_click(composer_token_click(cx));
        with_file_menu(&self.file_menu, textarea, cx)
            .key_context(AGENT_COMPOSER_CONTEXT)
            .capture_action(
                self.workspace_listener(move |this, _: &IndentInline, window, cx| {
                    if this.accept_prompt_suggestion(chat_key, window, cx) {
                        cx.stop_propagation();
                    } else {
                        cx.propagate();
                    }
                }),
            )
            .capture_action(self.workspace_listener(|this, enter: &Enter, window, cx| {
                if !enter.secondary && this.handle_skill_enter(enter.shift, window, cx) {
                    cx.stop_propagation();
                } else {
                    cx.propagate();
                }
            }))
            .capture_action(cx.listener(|this, _: &MoveUp, _, cx| {
                this.move_skill_selection(-1, cx);
            }))
            .capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
                this.move_skill_selection(1, cx);
            }))
            .capture_action(cx.listener(|this, _: &Escape, _, cx| {
                this.dismiss_skill_picker(cx);
            }))
            .capture_action(self.workspace_listener(move |this, _: &Paste, window, cx| {
                this.paste_agent_clipboard(chat_key, window, cx);
            }))
            .on_action(
                self.workspace_listener(move |this, _: &SteerAgentPrompt, window, cx| {
                    this.send_agent_prompt(chat_key, true, window, cx);
                }),
            )
            .when(suggestion_shown, |field| {
                field.child(self.render_prompt_suggestion_hint(chat_key, cx))
            })
    }

    fn render_prompt_suggestion_hint(&self, chat_key: ChatKey, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let hover_fg = theme.foreground;
        let hover_border = theme.muted_foreground;
        // The color of the field may let the box behind it through.
        let field = theme.tab_bar.blend(theme.input_background());
        let tooltip = tr!("agents.composer.use_suggested_message_tab");
        div()
            .absolute()
            // Inside the border of the field. A suggestion that is too long for it fades out
            // before the hint.
            .top_px()
            .bottom_px()
            .right_px()
            .pr_1p5()
            .rounded_r(theme.radius)
            .flex()
            .items_center()
            .bg(field)
            .child(
                div()
                    .absolute()
                    .right_full()
                    .top_0()
                    .bottom_0()
                    .w_8()
                    .bg(linear_gradient(
                        90.,
                        linear_color_stop(field.opacity(0.), 0.),
                        linear_color_stop(field, 1.),
                    )),
            )
            .child(
                div()
                    .id(("agent-prompt-suggestion-tab", chat_key.number()))
                    .debug_selector(|| String::from("agent-prompt-suggestion-tab"))
                    .px_1p5()
                    .py_0p5()
                    .rounded_sm()
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.tab_bar)
                    .text_size(rems(0.6875))
                    .line_height(rems(0.85))
                    .text_color(theme.muted_foreground)
                    .cursor_pointer()
                    .hover(move |style| style.text_color(hover_fg).border_color(hover_border))
                    .tooltip(move |window, cx| Tooltip::new(tooltip).build(window, cx))
                    .on_mouse_down(MouseButton::Left, |_, window, cx| {
                        window.prevent_default();
                        cx.stop_propagation();
                    })
                    .on_click(self.workspace_listener(move |this, _, window, cx| {
                        this.accept_prompt_suggestion(chat_key, window, cx);
                    }))
                    .child(tr!("agents.composer.tab_key")),
            )
    }

    pub(super) fn agent_textarea(&self, state: &Entity<TextareaState>) -> Textarea {
        let font_size = px(self.state.config.input_font_size);
        Textarea::new(state)
            .text_size(font_size)
            .line_height(font_size * 1.4)
    }

    /// The row above the prompt: usage and pasted images on the left; effort, the approval menu,
    /// and the schedule button on the right. Files and tabs become tokens in the prompt itself. The row is left out when it
    /// would be empty.
    fn render_context_chips_row(
        &self,
        session: AgentSessionRef<'_>,
        cx: &Context<'_, Self>,
    ) -> Option<Div> {
        let theme = cx.theme();
        let fg = theme.foreground;
        let muted = theme.muted_foreground;
        let chat_key = session.state.chat_key;
        let approval = self.render_approval_group(session, cx);
        let attaching = !session.state.pending_image_pastes.is_empty();
        let usage = self.render_usage_control(session, cx);
        if usage.is_none()
            && approval.is_none()
            && !attaching
            && session.state.attachments.is_empty()
        {
            return None;
        }

        let mut chips = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .flex_1()
            .min_w(px(0.0))
            .items_center()
            .gap_1();
        for (idx, chip) in session.state.attachments.iter().enumerate() {
            chips = chips.child(
                div()
                    .id(("remove-chip-btn", (chat_key.number() << 8) ^ (idx as u64)))
                    .cursor_pointer()
                    .on_click(self.workspace_listener(move |this, _, _, cx| {
                        let chat = this.agent_session(chat_key, cx);
                        let Some(mut attachments) = chat.map(|chat| chat.attachments.clone())
                        else {
                            return;
                        };
                        if idx < attachments.len() {
                            attachments.remove(idx);
                            cx.act_or_say(chat_key, ChatAction::SetAttachments { attachments });
                        }
                    }))
                    .child(render_attachment_chip(chip, theme.secondary, fg, true)),
            );
        }
        if attaching {
            chips = chips.child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(tr!("agents.composer.attaching_image")),
            );
        }
        Some(
            div()
                .flex()
                .flex_row()
                .items_start()
                .justify_between()
                .gap_1()
                .children(usage)
                .child(chips)
                .children(approval),
        )
    }

    /// Effort, the approval dropdown, and the button that plans the message for later, side by
    /// side at the right of the row above the prompt. `None` when none of them applies.
    fn render_approval_group(
        &self,
        session: AgentSessionRef<'_>,
        cx: &Context<'_, Self>,
    ) -> Option<Div> {
        let chat_key = session.state.chat_key;
        let fallback_options = composer_fallback_options(session.state, &self.state, cx);
        let config_options = fallback_options
            .as_deref()
            .unwrap_or(&session.state.config_options);
        let effort: Vec<_> = config_options
            .iter()
            .enumerate()
            .filter(|(_, opt)| opt.is_thought_option())
            .map(|(opt_idx, opt)| self.render_config_option_control(chat_key, opt_idx, opt))
            .collect();
        let approval = session
            .state
            .provider
            .supports_tool_approval()
            .then(|| self.render_approval_control(session, cx));
        let schedule = self
            .plans_messages(cx)
            .then(|| self.render_schedule_clock_button(chat_key));
        if effort.is_empty() && approval.is_none() && schedule.is_none() {
            return None;
        }
        Some(
            div()
                .flex()
                .flex_row()
                .flex_shrink_0()
                .items_center()
                .gap_1()
                .children(effort)
                .children(approval)
                .children(schedule),
        )
    }

    /// Uses the searchable & scrollable overlay picker for large lists (e.g. Cursor models),
    /// and a native popup dropdown menu for compact lists (Effort, Mode).
    fn render_config_option_control(
        &self,
        chat_key: ChatKey,
        opt_idx: usize,
        opt: &ConfigOption,
    ) -> impl IntoElement {
        let current_value = opt.current_value.clone();
        let button_label = format!("{} ▾", compact_choice_label(option_button_label(opt)));
        let icon = option_icon(opt).map(|icon| Icon::new(icon).xsmall());
        let option_id = opt.id.clone();
        let opt_label = opt.label.clone();

        if opt.choices.len() > SEARCHABLE_PICKER_THRESHOLD || opt.is_model_option() {
            let mut button = Button::new((
                "agent-opt-picker-btn",
                (chat_key.number() << 8) ^ (opt_idx as u64),
            ))
            .debug_selector(|| format!("chat-option-{}", opt.id))
            .xsmall()
            .ghost();
            if let Some(icon) = icon {
                button = button.icon(icon);
            }
            return button
                .label(button_label)
                .tooltip(tr!("agents.composer.choose_searchable", opt = opt.label))
                .on_click(self.workspace_listener(move |this, _, window, cx| {
                    this.open_agent_option_picker(
                        chat_key,
                        option_id.clone(),
                        opt_label.clone(),
                        window,
                        cx,
                    );
                }))
                .into_any_element();
        }

        let choices: Vec<(String, String)> = opt
            .choices
            .iter()
            .map(|c| (c.value.clone(), c.label.clone()))
            .collect();
        let workspace = self.workspace.clone();

        let mut button = Button::new((
            "agent-opt-menu",
            (chat_key.number() << 8) ^ (opt_idx as u64),
        ))
        .xsmall()
        .ghost();
        if let Some(icon) = icon {
            button = button.icon(icon);
        }
        button
            .label(button_label)
            .tooltip(opt.label.clone())
            .dropdown_menu(move |mut menu, _, _| {
                for (val, label) in &choices {
                    let val_clone = val.clone();
                    let opt_id = option_id.clone();
                    let ws = workspace.clone();
                    menu = menu.item(
                        PopupMenuItem::new(label.clone())
                            .checked(*val == current_value)
                            .on_click(move |_, _, cx| {
                                let _ = ws.update(cx, |_, cx| {
                                    Chat::set_agent_config_option(
                                        chat_key,
                                        opt_id.clone(),
                                        val_clone.clone(),
                                        cx,
                                    );
                                });
                            }),
                    );
                }
                menu
            })
            .into_any_element()
    }
}

impl Chat {
    pub fn render_dictation_language_menu(&self, cx: &ChatRenderContext<'_>) -> impl IntoElement {
        dictation_language_menu(cx.handle(), self.agent_state(cx).speech_locale)
    }
}

fn dictation_language_menu(
    workspace: ChatHandle,
    current: Option<&'static str>,
) -> impl IntoElement {
    const LANGUAGES: [(Option<&str>, creso_i18n::Key); 3] = [
        (None, tr_key!("agents.composer.detect_automatically")),
        (Some("de-DE"), tr_key!("agents.composer.german")),
        (Some("en-US"), tr_key!("agents.composer.english")),
    ];
    let language = LANGUAGES
        .iter()
        .find(|(locale, _)| *locale == current)
        .map_or(
            tr_key!("agents.composer.detect_automatically"),
            |(_, label)| *label,
        )
        .text();
    Button::new("settings-dictation-language")
        .small()
        .label(language)
        .tooltip(tr!("agents.composer.choose_dictation_language"))
        .dropdown_menu(move |mut menu, _, _| {
            for (locale, label) in LANGUAGES {
                let workspace = workspace.clone();
                menu = menu.item(
                    PopupMenuItem::new(label.text())
                        .checked(locale == current)
                        .on_click(move |_, window, cx| {
                            let _ = workspace.update(cx, |this, cx| {
                                this.set_agent_speech_locale(locale, window, cx);
                            });
                        }),
                );
            }
            menu
        })
}
