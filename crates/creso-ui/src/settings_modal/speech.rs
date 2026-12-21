use super::section::{SettingsSection, settings_page};
use crate::speech_models::{SpeechModelState, SpeechModels};
use crate::workspace::CresoWorkspace;
use creso_core::{AppConfig, SpeechEngine};
use creso_speech::SPEECH_MODELS;
use gpui_kit::component::{
    ActiveTheme, Disableable, Sizable,
    button::Button,
    input::{Input, InputEvent, InputState},
    menu::{DropdownMenu, PopupMenuItem},
};
use gpui_kit::{
    AppContext as _, Context, Div, Entity, IntoElement, ParentElement, Styled, Subscription,
    Window, div, px, rems,
};

impl CresoWorkspace {
    /// The comma-separated vocabulary field and the subscription that saves what is typed.
    pub(crate) fn speech_vocabulary_input(
        &self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> (Entity<InputState>, Subscription) {
        let initial = self.config.format_speech_vocabulary();
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Tauri, Hyprland, Pull Request")
                .default_value(initial)
        });
        let subscription = cx.subscribe_in(
            &input,
            window,
            |ws, state, event: &InputEvent, _window, cx| {
                if matches!(event, InputEvent::Change | InputEvent::PressEnter { .. }) {
                    let next = AppConfig::parse_speech_vocabulary(&state.read(cx).value());
                    ws.set_speech_vocabulary(next, cx);
                }
            },
        );
        (input, subscription)
    }

    fn model_action(
        spec: &'static creso_speech::SpeechModelSpec,
        status: &SpeechModelState,
        is_active: bool,
        cx: &Context<'_, Self>,
    ) -> gpui_kit::AnyElement {
        match status {
            SpeechModelState::Available | SpeechModelState::Failed(_) => {
                Button::new(format!("settings-speech-install-{}", spec.id))
                    .small()
                    .label(if matches!(status, SpeechModelState::Available) {
                        "Download"
                    } else {
                        "Retry"
                    })
                    .on_click(move |_, _, cx| SpeechModels::install(spec, cx))
                    .into_any_element()
            }
            SpeechModelState::Checking
            | SpeechModelState::Installing
            | SpeechModelState::Removing => div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(match status {
                    SpeechModelState::Checking => "Checking…",
                    SpeechModelState::Installing => "Downloading…",
                    _ => "Removing…",
                })
                .into_any_element(),
            SpeechModelState::Installed => {
                let workspace = cx.weak_entity();
                let model_id = spec.id;
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        Button::new(format!("settings-speech-use-{}", spec.id))
                            .small()
                            .label(if is_active { "Active" } else { "Use" })
                            .disabled(is_active)
                            .on_click(move |_, window, cx| {
                                let _ = workspace.update(cx, |this, cx| {
                                    this.set_speech_model(model_id, window, cx);
                                });
                            }),
                    )
                    .child(
                        Button::new(format!("settings-speech-remove-{}", spec.id))
                            .small()
                            .label("Remove")
                            .on_click(move |_, _, cx| SpeechModels::remove(spec, cx)),
                    )
                    .into_any_element()
            }
            SpeechModelState::RemovalFailed(_) => {
                Button::new(format!("settings-speech-retry-remove-{}", spec.id))
                    .small()
                    .label("Retry")
                    .on_click(move |_, _, cx| SpeechModels::remove(spec, cx))
                    .into_any_element()
            }
        }
    }

    pub(super) fn render_settings_speech(
        &self,
        settings: &super::SettingsModalState,
        query: &str,
        cx: &Context<'_, Self>,
    ) -> Option<Div> {
        let muted = cx.theme().muted_foreground;
        let mut dictation = SettingsSection::new("Dictation", query, &["microphone", "transcribe"]);
        if SpeechEngine::system_available() {
            dictation.row(
                "Dictation engine",
                &["system dictation", "local whisper"],
                |label| self.render_dictation_engine_row(label, cx),
            );
            dictation.row(
                "Dictation language",
                &["system language", "german", "english", "locale"],
                |label| {
                    self.render_setting_row(
                        label,
                        "Used by System dictation. Local Whisper detects the language automatically.",
                        self.render_dictation_language_menu(cx),
                        cx,
                    )
                },
            );
        } else if dictation.query().is_empty() {
            // No system dictation here (Linux): Local Whisper is the only engine.
            dictation.child(div().text_xs().text_color(muted).child(
                "Dictation uses a local Whisper model: it works offline and transcribes when you stop. Download a model to use it.",
            ));
        }

        if self.config.dictation_engine() == SpeechEngine::Local {
            dictation.row(
                "Vocabulary",
                &["words", "terms", "names", "spelling", "whisper prompt"],
                |label| {
                    self.render_setting_row(
                        label,
                        "Names and technical terms Local Whisper should expect (comma-separated)",
                        div()
                            .w(rems(14.0))
                            .child(Input::new(&settings.speech_vocabulary_input)),
                        cx,
                    )
                },
            );
        }

        let mut models = SettingsSection::new(
            "Whisper models",
            dictation.query(),
            &["offline models", "local whisper"],
        );
        for spec in SPEECH_MODELS {
            models.row(spec.label, &[spec.id, "download model"], |_| {
                Self::render_speech_model_row(spec, &self.config.speech_model, cx)
            });
        }
        if let Some(models) = models.finish(muted) {
            dictation.child(models);
        }

        settings_page([dictation.finish(muted)])
    }

    fn render_dictation_engine_row(&self, label: &'static str, cx: &Context<'_, Self>) -> Div {
        let engine = self.config.speech_engine;
        let workspace = cx.weak_entity();

        self.render_setting_row(
            label,
            "System transcribes while you speak. Local Whisper works offline and transcribes when you stop.",
            Button::new("settings-speech-engine")
                .small()
                .label(format!("{} ▾", engine.display_name()))
                .dropdown_menu(move |menu, _, _| {
                    let ws_system = workspace.clone();
                    let ws_local = workspace.clone();
                    menu.item(
                        PopupMenuItem::new("System — live OS dictation")
                            .checked(engine == SpeechEngine::System)
                            .on_click(move |_, window, cx| {
                                let _ = ws_system.update(cx, |this, cx| {
                                    this.set_speech_engine(SpeechEngine::System, window, cx);
                                });
                            }),
                    )
                    .item(
                        PopupMenuItem::new("Local Whisper — offline, stop to transcribe")
                            .checked(engine == SpeechEngine::Local)
                            .on_click(move |_, window, cx| {
                                let _ = ws_local.update(cx, |this, cx| {
                                    this.set_speech_engine(SpeechEngine::Local, window, cx);
                                });
                            }),
                    )
                })
                .into_any_element(),
            cx,
        )
    }

    fn render_speech_model_row(
        spec: &'static creso_speech::SpeechModelSpec,
        active_model: &str,
        cx: &Context<'_, Self>,
    ) -> Div {
        let status = cx.global::<SpeechModels>().status(spec.id).clone();
        let is_active = active_model == spec.id;
        let title = format!("{} · {}", spec.label, spec.size_label());
        let blurb = if is_active {
            format!("{} · Active", spec.blurb)
        } else {
            spec.blurb.to_owned()
        };

        let action = Self::model_action(spec, &status, is_active, cx);

        let theme = cx.theme();
        let mut row = div().flex().flex_col().gap_2().child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_3()
                .px_2p5()
                .py_1p5()
                .rounded_md()
                .bg(theme.sidebar)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w(px(0.0))
                        .gap_0p5()
                        .child(div().text_xs().text_color(theme.foreground).child(title))
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(blurb),
                        ),
                )
                .child(div().flex_shrink_0().child(action)),
        );
        if let SpeechModelState::Failed(message) | SpeechModelState::RemovalFailed(message) = status
        {
            row = row.child(
                div()
                    .px_2()
                    .text_xs()
                    .text_color(theme.danger)
                    .child(message),
            );
        }
        row
    }
}
