use super::attachments::{inline_token_icons, render_attachment_chip, render_inline_token};
use super::chip_preview_dialog::composer_token_click;
use super::dormant_options::{composer_fallback_options, option_button_label};
use crate::actions::{AGENT_COMPOSER_CONTEXT, SteerAgentPrompt};
use crate::agent_panel::AgentSessionRef;
use crate::agent_panel::file_picker::with_file_menu;
use crate::agent_panel::{AgentPanelView, surface::AgentPanelEvent};
use crate::speech_models::{SpeechModelState, SpeechModels};
use crate::workspace::CresoWorkspace;
use creso_agents::{AgentRunState, ApprovalMode, ConfigOption, LocalSessionId};
use creso_core::SpeechEngine;
use creso_speech::SPEECH_MODELS;
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::{
    ActiveTheme, Disableable, Icon, Selectable, Sizable,
    button::{Button, ButtonVariants},
    input::{Enter, Escape, Input, MoveDown, MoveUp, Paste, Textarea, TextareaState},
    menu::{DropdownMenu, PopupMenuItem},
    speech::{SpeechState, SpeechStatus},
};
use gpui_kit::{
    Context, Div, Entity, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, StyleRefinement, Styled, WeakEntity, div, px, rems,
};

/// Options with more choices than this threshold open the searchable & scrollable overlay picker.
const SEARCHABLE_PICKER_THRESHOLD: usize = 6;

/// Fixed approval chip of an unattended chat (Creso Pilot, routines): it approves every action
/// whatever the workspace's approval mode is, so it offers no menu.
fn full_auto_chip(local_id: u64) -> Button {
    Button::new(("agent-approval-mode", local_id))
        .xsmall()
        .ghost()
        .label(ApprovalMode::AutoApprove.display_name())
        .tooltip("This chat was started by Creso Pilot or a routine and approves every action.")
}

impl AgentPanelView {
    pub(super) fn render_session_composer(
        &self,
        session: AgentSessionRef<'_>,
        cx: &Context<'_, Self>,
    ) -> Div {
        let theme = cx.theme();
        let local_id = session.state.local_id;
        let is_busy = session.state.run_state.is_busy();
        let queues_behind_another_prompt = is_busy
            && (session.state.run_state != AgentRunState::Connecting
                || !session.state.prompt_queue.is_empty());

        let controls_left = self.render_composer_left_controls(session, cx);

        let planned_enabled = self.state.config.planned_messages_enabled;
        let schedule_active = self.state.schedule_picker.is_some();
        let mut controls_right = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .child(self.render_dictation_controls(cx));
        if planned_enabled {
            controls_right = controls_right.child(self.render_schedule_clock_button(local_id));
        }
        controls_right = controls_right.child(
            Button::new(("agent-send-queue-btn", local_id))
                .xsmall()
                .icon(Icon::new(LucideIcon::ArrowUp).xsmall())
                .disabled(session.state.send_blocked())
                .tooltip({
                    let dictating = self.speech_ui.status.is_active()
                        && self.state.config.speech_engine == SpeechEngine::Local;
                    if dictating {
                        String::from("Stop, transcribe, and send")
                    } else if schedule_active {
                        String::from("Schedule prompt (Enter)")
                    } else if queues_behind_another_prompt {
                        String::from("Queue prompt (Enter)")
                    } else {
                        String::from("Send prompt (Enter)")
                    }
                })
                .on_click(self.workspace_listener(move |this, _, window, cx| {
                    if !this.handle_skill_enter(false, window, cx) {
                        this.send_agent_prompt(local_id, false, window, cx);
                    }
                })),
        );

        let waiting_usage_limit = session.state.usage_limit_continue.is_some();
        if is_busy || waiting_usage_limit {
            controls_right = controls_right.child(
                Button::new(("agent-stop-turn-btn", local_id))
                    .xsmall()
                    .icon(Icon::new(LucideIcon::Square).xsmall())
                    .tooltip(if is_busy {
                        "Stop turn"
                    } else {
                        "Cancel automatic continue"
                    })
                    .on_click(self.workspace_listener(move |this, _, _, cx| {
                        this.cancel_agent_turn(local_id, cx);
                    })),
            );
        }

        let has_inline_tokens = !self.state.prompt_input.read(cx).tokens().is_empty();
        div()
            .flex()
            .flex_col()
            .gap_1p5()
            .p_2()
            .rounded_lg()
            .bg(theme.tab_bar)
            .border_1()
            .border_color(theme.border)
            .child(self.render_context_chips_row(session, has_inline_tokens, cx))
            .children(self.render_skill_picker(cx))
            .child(self.render_prompt_field(local_id, cx))
            .children(self.state.skill_command_error.as_ref().map(|message| {
                div()
                    .text_xs()
                    .text_color(theme.danger)
                    .child(message.clone())
            }))
            .children(self.render_composer_schedule_editor(cx))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_1()
                    .child(controls_left)
                    .child(controls_right),
            )
    }

    fn render_composer_left_controls(
        &self,
        session: AgentSessionRef<'_>,
        cx: &Context<'_, Self>,
    ) -> Div {
        let local_id = session.state.local_id;
        let mut controls = div().flex().flex_row().flex_wrap().items_center().gap_1();
        let fallback_options = composer_fallback_options(session.state, &self.state.profiles, cx);
        let config_options = fallback_options
            .as_deref()
            .unwrap_or(&session.state.config_options);
        for (opt_idx, opt) in config_options.iter().enumerate() {
            controls = controls.child(self.render_config_option_control(local_id, opt_idx, opt));
        }
        if session.state.provider.supports_tool_approval() {
            controls = if session.state.full_auto {
                controls.child(full_auto_chip(local_id))
            } else {
                controls.child(self.render_approval_mode_dropdown(local_id))
            };
        }
        controls
    }

    fn render_composer_schedule_editor(&self, cx: &Context<'_, Self>) -> Option<Div> {
        if !self.state.config.planned_messages_enabled {
            return None;
        }
        let picker = self.state.schedule_picker.as_ref()?;
        let theme = cx.theme();
        let preview = self.composer_schedule_send_at(cx).map_or_else(
            || String::from("Enter a valid time"),
            |send_at| {
                crate::agent_panel::schedule::format_send_at(send_at, &jiff::ZonedDateTime::now())
            },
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
                                .child("Send at"),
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
                        .label("Clear")
                        .tooltip("Send immediately instead")
                        .on_click(self.workspace_listener(|this, _, _, cx| {
                            this.clear_agent_schedule_picker(cx);
                        })),
                ),
        )
    }

    fn render_schedule_time_field(
        &self,
        input: &Entity<gpui_kit::component::input::InputState>,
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

    fn render_schedule_clock_button(&self, local_id: LocalSessionId) -> impl IntoElement {
        let active = self.state.schedule_picker.is_some();
        Button::new(("agent-schedule-clock", local_id))
            .xsmall()
            .ghost()
            .icon(Icon::new(LucideIcon::Clock).xsmall())
            .selected(active)
            .tooltip(if active {
                "Close schedule time"
            } else {
                "Plan message for later"
            })
            .on_click(self.workspace_listener(|this, _, window, cx| {
                this.toggle_agent_schedule_picker(window, cx);
            }))
    }

    fn composer_schedule_send_at(&self, cx: &Context<'_, Self>) -> Option<std::time::SystemTime> {
        let picker = self.state.schedule_picker.as_ref()?;
        let hour = crate::agent_panel::schedule::parse_hour(&picker.hour_input.read(cx).value())?;
        let minute =
            crate::agent_panel::schedule::parse_minute(&picker.minute_input.read(cx).value())?;
        crate::agent_panel::schedule::resolve_send_at(&jiff::ZonedDateTime::now(), hour, minute)
    }

    fn render_prompt_field(&self, local_id: LocalSessionId, cx: &Context<'_, Self>) -> Div {
        let token_icons = inline_token_icons(&self.state.inline_attachments);
        let textarea = self
            .agent_textarea(&self.state.prompt_input)
            .token(move |token, _, _| render_inline_token(token, &token_icons))
            .on_token_click(composer_token_click(cx));
        with_file_menu(&self.file_menu, textarea, cx)
            .key_context(AGENT_COMPOSER_CONTEXT)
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
                this.paste_agent_clipboard(local_id, window, cx);
            }))
            .on_action(
                self.workspace_listener(move |this, _: &SteerAgentPrompt, window, cx| {
                    this.send_agent_prompt(local_id, true, window, cx);
                }),
            )
    }

    pub(super) fn agent_textarea(&self, state: &Entity<TextareaState>) -> Textarea {
        let font_size = px(self.state.config.input_font_size);
        Textarea::new(state)
            .text_size(font_size)
            .line_height(font_size * 1.4)
    }

    fn render_dictation_controls(&self, cx: &Context<'_, Self>) -> Div {
        let local_engine = self.state.config.speech_engine == SpeechEngine::Local;
        let needs_model = local_engine
            && !matches!(
                cx.global::<SpeechModels>()
                    .status(&self.state.config.speech_model),
                SpeechModelState::Installed
            );
        // Use the mirrored snapshot — never `speech_state.read` here, or level
        // ticks / waveform animation frames dirty the whole panel and flicker hover.
        let status = self.speech_ui.status;
        let capturing = status.is_capturing();
        // Local Whisper availability tracks the model file; once Settings marks it
        // installed, treat the control as available even if the snapshot is stale.
        let available = self.speech_ui.available || (local_engine && !needs_model);
        let (icon, label) = if status == SpeechStatus::Stopping {
            (LucideIcon::RefreshCw, "Transcribing…")
        } else if capturing {
            (
                LucideIcon::Square,
                if local_engine {
                    "Stop and transcribe"
                } else {
                    "Stop and insert dictation"
                },
            )
        } else if needs_model {
            (LucideIcon::Mic, "Download a Whisper model in Settings")
        } else if !available {
            (LucideIcon::Mic, "Dictation unavailable for this language")
        } else {
            (LucideIcon::Mic, "Start dictation")
        };
        let speech = self.state.speech_state.clone();
        let mut controls = div().flex().items_center().gap_1().child(
            Button::new("agent-dictation-record")
                .xsmall()
                .ghost()
                .icon(Icon::new(icon).xsmall())
                .tooltip(label)
                .accessibility_label(label)
                .loading(status == SpeechStatus::Stopping)
                .disabled(!needs_model && !available)
                .on_click({
                    let workspace = self.workspace.clone();
                    move |_, window, cx| {
                        if needs_model {
                            let _ = workspace.update(cx, |this, cx| {
                                this.open_speech_settings(window, cx);
                            });
                            return;
                        }
                        speech.update(cx, SpeechState::toggle);
                    }
                }),
        );
        if capturing && local_engine {
            // Must be `.cached` with a definite size: the agent panel itself is
            // cached, and GPUI only splices nested dirty views without rebuilding
            // the panel when those nested views are cached too. Without this,
            // waveform animation frames rebuild the whole fullscreen composer
            // and hover/tooltips flicker.
            controls = controls.child(
                self.dictation_waveform.clone().cached(
                    StyleRefinement::default()
                        .w(px(120.))
                        .h(px(12.))
                        .flex_shrink_0(),
                ),
            );
        }
        if status.is_active() {
            let speech = self.state.speech_state.clone();
            controls = controls.child(
                Button::new("agent-dictation-cancel")
                    .xsmall()
                    .ghost()
                    .icon(Icon::new(LucideIcon::X).xsmall())
                    .tooltip("Discard dictation")
                    .accessibility_label("Discard dictation")
                    .on_click(move |_, _, cx| speech.update(cx, SpeechState::cancel)),
            );
        } else if local_engine {
            controls = controls.child(self.render_dictation_model_menu());
        } else {
            controls = controls.child(self.render_dictation_language_menu());
        }
        controls
    }

    fn render_dictation_model_menu(&self) -> impl IntoElement {
        let workspace = self.workspace.clone();
        let active_model = self.state.config.speech_model.clone();
        let model_label = SPEECH_MODELS
            .iter()
            .find(|spec| spec.id == active_model)
            .map_or("Model", |spec| spec.label);
        Button::new("agent-dictation-model")
            .xsmall()
            .ghost()
            .label(model_label)
            .tooltip("Choose Whisper model")
            .dropdown_menu(move |mut menu, _, cx| {
                for spec in SPEECH_MODELS {
                    let workspace = workspace.clone();
                    let installed = matches!(
                        cx.global::<SpeechModels>().status(spec.id),
                        SpeechModelState::Installed
                    );
                    let checked = spec.id == active_model;
                    let label = if installed {
                        format!("{} · {}", spec.label, spec.size_label())
                    } else {
                        format!("{} · Download in Settings", spec.label)
                    };
                    menu = menu.item(PopupMenuItem::new(label).checked(checked).on_click(
                        move |_, window, cx| {
                            let _ = workspace.update(cx, |this, cx| {
                                if installed {
                                    this.set_speech_model(spec.id, window, cx);
                                } else {
                                    this.open_speech_settings(window, cx);
                                }
                            });
                        },
                    ));
                }
                menu
            })
    }

    fn render_dictation_language_menu(&self) -> impl IntoElement {
        dictation_language_menu(self.workspace.clone(), self.state.speech_locale, true)
    }

    fn render_approval_mode_dropdown(&self, local_id: u64) -> impl IntoElement {
        let current = self
            .state
            .attached_cwd
            .as_deref()
            .map_or_else(ApprovalMode::default, |cwd| {
                self.state.profiles.approval_mode_for_workspace(cwd)
            });
        let workspace = self.workspace.clone();
        Button::new(("agent-approval-mode", local_id))
            .xsmall()
            .ghost()
            .label(format!("{} ▾", current.display_name()))
            .tooltip(current.description())
            .dropdown_menu(move |menu, _, _| {
                let ws_ask = workspace.clone();
                let ws_smart = workspace.clone();
                let ws_full = workspace.clone();
                menu.item(
                    PopupMenuItem::new("Ask — confirm every action")
                        .checked(current == ApprovalMode::Ask)
                        .on_click(move |_, _, cx| {
                            let _ = ws_ask.update(cx, |this, cx| {
                                this.set_agent_approval_mode(ApprovalMode::Ask, cx);
                            });
                        }),
                )
                .item(
                    PopupMenuItem::new("Auto — auto-decide safe vs. risky")
                        .checked(current == ApprovalMode::Auto)
                        .on_click(move |_, _, cx| {
                            let _ = ws_smart.update(cx, |this, cx| {
                                this.set_agent_approval_mode(ApprovalMode::Auto, cx);
                            });
                        }),
                )
                .item(
                    PopupMenuItem::new("Full Auto — approve everything")
                        .checked(current == ApprovalMode::AutoApprove)
                        .on_click(move |_, _, cx| {
                            let _ = ws_full.update(cx, |this, cx| {
                                this.set_agent_approval_mode(ApprovalMode::AutoApprove, cx);
                            });
                        }),
                )
            })
    }

    fn render_context_chips_row(
        &self,
        session: AgentSessionRef<'_>,
        has_inline_tokens: bool,
        cx: &Context<'_, Self>,
    ) -> Div {
        let theme = cx.theme();
        let fg = theme.foreground;
        let muted = theme.muted_foreground;
        let local_id = session.state.local_id;

        let mut attach_row = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap_1()
            .child(
                Button::new(("attach-ctx-btn", local_id))
                    .xsmall()
                    .ghost()
                    .icon(Icon::new(LucideIcon::Plus).xsmall())
                    .label("Context")
                    .tooltip(crate::actions::shortcut_text(
                        "Attach file, editor, or terminal selection ({attach_selection_to_agent}) — or drag & drop files/tabs here",
                    ))
                    .on_click(cx.listener(|_, _, _, cx| {
                        cx.emit(AgentPanelEvent::RequestAttachActiveTab);
                    })),
            );

        for (idx, chip) in session.state.attachments.iter().enumerate() {
            attach_row = attach_row.child(
                div()
                    .id(("remove-chip-btn", (local_id << 8) ^ (idx as u64)))
                    .cursor_pointer()
                    .on_click(self.workspace_listener(move |this, _, _, cx| {
                        let cwd = this.bound_agent_cwd(cx);
                        crate::agent_registry::AgentRegistry::with_session_mut(
                            &cwd,
                            local_id,
                            true,
                            cx,
                            |s| {
                                if idx < s.attachments.len() {
                                    s.attachments.remove(idx);
                                }
                            },
                        );
                        cx.notify();
                    }))
                    .child(render_attachment_chip(chip, theme.secondary, fg, true)),
            );
        }

        if !session.state.pending_image_pastes.is_empty() {
            attach_row =
                attach_row.child(div().text_xs().text_color(muted).child("Attaching image…"));
        } else if session.state.attachments.is_empty() && !has_inline_tokens {
            attach_row = attach_row.child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child("Drop files or tabs to attach"),
            );
        }
        attach_row
    }

    /// Uses the searchable & scrollable overlay picker for large lists (e.g. Cursor models),
    /// and a native popup dropdown menu for compact lists (Effort, Mode).
    fn render_config_option_control(
        &self,
        local_id: u64,
        opt_idx: usize,
        opt: &ConfigOption,
    ) -> impl IntoElement {
        let current_value = opt.current_value.clone();
        let button_label = format!("{} ▾", option_button_label(opt));
        let option_id = opt.id.clone();
        let opt_label = opt.label.clone();

        if opt.choices.len() > SEARCHABLE_PICKER_THRESHOLD || opt.is_model_option() {
            return Button::new(("agent-opt-picker-btn", (local_id << 8) ^ (opt_idx as u64)))
                .xsmall()
                .ghost()
                .label(button_label)
                .tooltip(format!("Choose {} (searchable)", opt.label))
                .on_click(self.workspace_listener(move |this, _, window, cx| {
                    this.open_agent_option_picker(
                        local_id,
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

        Button::new(("agent-opt-menu", (local_id << 8) ^ (opt_idx as u64)))
            .xsmall()
            .ghost()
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
                                let _ = ws.update(cx, |this, cx| {
                                    this.set_agent_config_option(
                                        local_id,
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

impl CresoWorkspace {
    pub(crate) fn render_dictation_language_menu(
        &self,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        dictation_language_menu(cx.weak_entity(), self.agent_state(cx).speech_locale, false)
    }
}

fn dictation_language_menu(
    workspace: WeakEntity<CresoWorkspace>,
    current: Option<&'static str>,
    compact: bool,
) -> impl IntoElement {
    const LANGUAGES: [(Option<&str>, &str, &str); 3] = [
        (None, "System", "System language"),
        (Some("de-DE"), "DE", "German"),
        (Some("en-US"), "EN", "English"),
    ];
    let language = LANGUAGES
        .iter()
        .find(|(locale, _, _)| *locale == current)
        .map_or(
            "System language",
            |(_, short, full)| if compact { *short } else { *full },
        );
    let button = if compact {
        Button::new("agent-dictation-language").xsmall().ghost()
    } else {
        Button::new("settings-dictation-language").small()
    };
    button
        .label(language)
        .tooltip("Choose dictation language")
        .dropdown_menu(move |mut menu, _, _| {
            for (locale, _, label) in LANGUAGES {
                let workspace = workspace.clone();
                menu = menu.item(
                    PopupMenuItem::new(label)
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
