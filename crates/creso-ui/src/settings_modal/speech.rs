use super::section::{SettingsSection, settings_page};
use crate::speech_models::{SpeechModelState, SpeechModels};
use crate::tts_models::TtsModels;
use crate::workspace::CresoWorkspace;
use creso_core::SpeechEngine;
use creso_speech::{SPEECH_MODELS, TTS_MODELS};
use gpui_kit::component::{
    ActiveTheme, Disableable, Sizable,
    button::Button,
    menu::{DropdownMenu, PopupMenuItem},
};
use gpui_kit::{Context, Div, IntoElement, ParentElement, Styled, div, px};

impl CresoWorkspace {
    pub(super) fn render_settings_speech(
        &self,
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

        let mut read_aloud =
            SettingsSection::new("Read aloud", query, &["piper", "tts", "voice", "speak"]);
        if read_aloud.query().is_empty() {
            read_aloud.child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child("Download a voice to read finished chat messages aloud."),
            );
        }
        // Until the user picks a voice, the one matching the system language is active.
        let active_voice = creso_speech::resolve_tts_model(self.config.tts_model.as_deref());
        for spec in TTS_MODELS {
            read_aloud.row(spec.label, &[spec.id, "download voice"], |_| {
                Self::render_tts_model_row(spec, active_voice, cx)
            });
        }

        settings_page([dictation.finish(muted), read_aloud.finish(muted)])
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

    fn render_tts_model_row(
        spec: &'static creso_speech::TtsModelSpec,
        active_model: &str,
        cx: &Context<'_, Self>,
    ) -> Div {
        let status = cx.global::<TtsModels>().status(spec.id).clone();
        let is_active = active_model == spec.id;
        let title = format!("{} · {}", spec.label, spec.size_label());
        let blurb = if is_active {
            format!("{} · Active", spec.blurb)
        } else {
            spec.blurb.to_owned()
        };

        let action = match &status {
            SpeechModelState::Available => Button::new(format!("settings-tts-install-{}", spec.id))
                .small()
                .label("Download")
                .on_click(move |_, _, cx| TtsModels::install(spec, cx))
                .into_any_element(),
            SpeechModelState::Installing => div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child("Downloading…")
                .into_any_element(),
            SpeechModelState::Removing => div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child("Removing…")
                .into_any_element(),
            SpeechModelState::Installed => {
                let workspace = cx.weak_entity();
                let model_id = spec.id;
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        Button::new(format!("settings-tts-use-{}", spec.id))
                            .small()
                            .label(if is_active { "Active" } else { "Use" })
                            .disabled(is_active)
                            .on_click(move |_, window, cx| {
                                let _ = workspace.update(cx, |this, cx| {
                                    this.set_tts_model(model_id, window, cx);
                                });
                            }),
                    )
                    .child(
                        Button::new(format!("settings-tts-remove-{}", spec.id))
                            .small()
                            .label("Remove")
                            .on_click(move |_, _, cx| TtsModels::remove(spec, cx)),
                    )
                    .into_any_element()
            }
            SpeechModelState::Failed(_) => Button::new(format!("settings-tts-retry-{}", spec.id))
                .small()
                .label("Retry")
                .on_click(move |_, _, cx| TtsModels::install(spec, cx))
                .into_any_element(),
        };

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
        if let SpeechModelState::Failed(message) = status {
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

        let action = match &status {
            SpeechModelState::Available => {
                Button::new(format!("settings-speech-install-{}", spec.id))
                    .small()
                    .label("Download")
                    .on_click(move |_, _, cx| SpeechModels::install(spec, cx))
                    .into_any_element()
            }
            SpeechModelState::Installing => div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child("Downloading…")
                .into_any_element(),
            SpeechModelState::Removing => div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child("Removing…")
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
            SpeechModelState::Failed(_) => {
                Button::new(format!("settings-speech-retry-{}", spec.id))
                    .small()
                    .label("Retry")
                    .on_click(move |_, _, cx| SpeechModels::install(spec, cx))
                    .into_any_element()
            }
        };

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
        if let SpeechModelState::Failed(message) = status {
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
