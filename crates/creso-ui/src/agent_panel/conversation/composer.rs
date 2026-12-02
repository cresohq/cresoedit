use super::attachments::{inline_token_icons, render_attachment_chip, render_inline_token};
use crate::actions::AGENT_COMPOSER_CONTEXT;
use crate::agent_panel::AgentSessionRef;
use crate::workspace::CresoWorkspace;
use creso_agents::{ApprovalMode, ConfigOption, LocalSessionId};
use creso_core::SpeechEngine;
use creso_speech::{SPEECH_MODELS, model_installed};
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::{
    ActiveTheme, Disableable, Icon, Sizable,
    button::{Button, ButtonVariants},
    input::{Enter, Escape, MoveDown, MoveUp, Paste, Textarea, TextareaState},
    menu::{DropdownMenu, PopupMenuItem},
    speech::{SpeechState, SpeechStatus, SpeechWaveform},
};
use gpui_kit::{
    Context, Div, Entity, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, px,
};

/// Options with more choices than this threshold open the searchable & scrollable overlay picker.
const SEARCHABLE_PICKER_THRESHOLD: usize = 6;

impl CresoWorkspace {
    pub(super) fn render_session_composer(
        &self,
        session: AgentSessionRef<'_>,
        cx: &Context<'_, Self>,
    ) -> Div {
        let theme = cx.theme();
        let local_id = session.state.local_id;
        let is_busy = session.state.run_state.is_busy();

        let mut controls_left = div().flex().flex_row().flex_wrap().items_center().gap_1();

        for (opt_idx, opt) in session.state.config_options.iter().enumerate() {
            controls_left = controls_left.child(Self::render_config_option_control(
                local_id, opt_idx, opt, cx,
            ));
        }

        if session.state.provider.supports_tool_approval() {
            controls_left = controls_left.child(self.render_approval_mode_dropdown(local_id, cx));
        }

        let mut controls_right = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .child(self.render_dictation_controls(cx))
            .child(
                Button::new(("agent-send-queue-btn", local_id))
                    .xsmall()
                    .icon(Icon::new(LucideIcon::ArrowUp).xsmall())
                    .disabled(
                        session.state.rewinding || !session.state.pending_image_pastes.is_empty(),
                    )
                    .tooltip({
                        let dictating = self.agents.speech_state.read(cx).status().is_active()
                            && self.config.speech_engine == SpeechEngine::Local;
                        if dictating {
                            "Stop, transcribe, and send"
                        } else if is_busy {
                            "Queue prompt (Enter)"
                        } else {
                            "Send prompt (Enter)"
                        }
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if !this.handle_skill_enter(false, window, cx) {
                            this.send_agent_prompt(local_id, window, cx);
                        }
                    })),
            );

        if is_busy {
            controls_right = controls_right.child(
                Button::new(("agent-stop-turn-btn", local_id))
                    .xsmall()
                    .icon(Icon::new(LucideIcon::Square).xsmall())
                    .tooltip("Stop turn")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.cancel_agent_turn(local_id, cx);
                    })),
            );
        }

        let has_inline_tokens = !self.agents.prompt_input.read(cx).tokens().is_empty();
        div()
            .flex()
            .flex_col()
            .gap_1p5()
            .p_2()
            .rounded_lg()
            .bg(theme.tab_bar)
            .border_1()
            .border_color(theme.border)
            .child(Self::render_context_chips_row(
                session,
                has_inline_tokens,
                cx,
            ))
            .children(self.render_skill_picker(cx))
            .child(self.render_prompt_field(local_id, cx))
            .children(self.agents.skill_command_error.as_ref().map(|message| {
                div()
                    .text_xs()
                    .text_color(theme.danger)
                    .child(message.clone())
            }))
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

    fn render_prompt_field(&self, local_id: LocalSessionId, cx: &Context<'_, Self>) -> Div {
        let token_icons = inline_token_icons(&self.agents.inline_attachments);
        div()
            .key_context(AGENT_COMPOSER_CONTEXT)
            .capture_action(cx.listener(|this, enter: &Enter, window, cx| {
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
            .capture_action(cx.listener(move |this, _: &Paste, window, cx| {
                this.paste_agent_clipboard(local_id, window, cx);
            }))
            .child(
                self.agent_textarea(&self.agents.prompt_input)
                    .token(move |token, _, _| render_inline_token(token, &token_icons)),
            )
    }

    pub(super) fn agent_textarea(&self, state: &Entity<TextareaState>) -> Textarea {
        let font_size = px(self.config.agent_input_font_size * self.config.ui_scale);
        Textarea::new(state)
            .text_size(font_size)
            .line_height(font_size * 1.4)
    }

    fn render_dictation_controls(&self, cx: &Context<'_, Self>) -> Div {
        let local_engine = self.config.speech_engine == SpeechEngine::Local;
        let needs_model = local_engine && !model_installed(&self.config.speech_model);
        let state = self.agents.speech_state.read(cx);
        let status = state.status();
        let capturing = status.is_capturing();
        let available = status.is_active() || state.is_available(cx);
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
        let speech = self.agents.speech_state.clone();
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
                    let workspace = cx.weak_entity();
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
            controls = controls.child(
                SpeechWaveform::new(&self.agents.speech_state)
                    .liquid()
                    .xsmall()
                    .w(px(120.)),
            );
        }
        if status.is_active() {
            let speech = self.agents.speech_state.clone();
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
            controls = controls.child(self.render_dictation_model_menu(cx));
        } else {
            controls = controls.child(self.render_dictation_language_menu(true, cx));
        }
        controls
    }

    fn render_dictation_model_menu(&self, cx: &Context<'_, Self>) -> impl IntoElement {
        let workspace = cx.weak_entity();
        let active_model = self.config.speech_model.clone();
        let model_label = SPEECH_MODELS
            .iter()
            .find(|spec| spec.id == active_model)
            .map_or("Model", |spec| spec.label);
        Button::new("agent-dictation-model")
            .xsmall()
            .ghost()
            .label(model_label)
            .tooltip("Choose Whisper model")
            .dropdown_menu(move |mut menu, _, _| {
                for spec in SPEECH_MODELS {
                    let workspace = workspace.clone();
                    let installed = model_installed(spec.id);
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

    pub(crate) fn render_dictation_language_menu(
        &self,
        compact: bool,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        const LANGUAGES: [(Option<&str>, &str, &str); 3] = [
            (None, "System", "System language"),
            (Some("de-DE"), "DE", "German"),
            (Some("en-US"), "EN", "English"),
        ];
        let workspace = cx.weak_entity();
        let current = self.agents.speech_locale;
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

    fn render_approval_mode_dropdown(
        &self,
        local_id: u64,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let current = self
            .agents
            .profiles
            .approval_mode_for_workspace(&self.active_agent_cwd());
        let workspace = cx.weak_entity();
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
                    .tooltip(
                        "Attach file, editor, or terminal selection (⌘⇧L) — or drag & drop files/tabs here",
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.attach_active_editor_context_to_agent(window, cx);
                    })),
            );

        for (idx, chip) in session.state.attachments.iter().enumerate() {
            attach_row = attach_row.child(
                div()
                    .id(("remove-chip-btn", (local_id << 8) ^ (idx as u64)))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let cwd = this.bound_agent_cwd();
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
        local_id: u64,
        opt_idx: usize,
        opt: &ConfigOption,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let current_value = opt.current_value.clone();
        let current_label = opt
            .choices
            .iter()
            .find(|c| c.value == current_value)
            .map_or(current_value.as_str(), |c| c.label.as_str());
        let button_label = format!("{current_label} ▾");
        let option_id = opt.id.clone();
        let opt_label = opt.label.clone();

        if opt.choices.len() > SEARCHABLE_PICKER_THRESHOLD || opt.is_model_option() {
            return Button::new(("agent-opt-picker-btn", (local_id << 8) ^ (opt_idx as u64)))
                .xsmall()
                .ghost()
                .label(button_label)
                .tooltip(format!("Choose {} (searchable)", opt.label))
                .on_click(cx.listener(move |this, _, window, cx| {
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
        let workspace = cx.weak_entity();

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
