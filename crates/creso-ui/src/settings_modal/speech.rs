//! Settings → Speech: dictation, its models, and the voice of CresoEdit.

mod live_voice;

pub(crate) use live_voice::{live_voice_row, read_aloud_row};

use super::controls::setting_field;
use super::section::setting_row_layout;
use super::section::{SettingsSection, settings_page};
use crate::workspace::CresoWorkspace;
use creso_core::AppConfig;
use creso_kit::component::{
    ActiveTheme, Disableable, Sizable,
    button::Button,
    input::{Input, InputEvent, InputState},
};
use creso_kit::{
    AppContext as _, Context, Div, Entity, IntoElement, ParentElement, Styled, Subscription,
    Window, div,
};
use creso_speech::SPEECH_MODELS;
use creso_ui_chat::speech_models::{SpeechModelState, SpeechModels};
use creso_ui_shared::localized_input::LocalizedPlaceholder as _;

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
                .localized_placeholder(
                    || tr!("settings.speech.tauri_hyprland_pull_request"),
                    window,
                    cx,
                )
                .default_value(initial)
        });
        let subscription = cx.subscribe_in(
            &input,
            window,
            |ws, state, event: &InputEvent, _window, cx| {
                if matches!(event, InputEvent::Change | InputEvent::PressEnter { .. }) {
                    let next = AppConfig::parse_speech_vocabulary(&state.read(cx).value());
                    ws.with_chat(cx, |chat, cx| chat.set_speech_vocabulary(next, cx));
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
    ) -> creso_kit::AnyElement {
        match status {
            SpeechModelState::Available | SpeechModelState::Failed(_) => {
                Button::new(format!("settings-speech-install-{}", spec.id))
                    .small()
                    .label(if matches!(status, SpeechModelState::Available) {
                        tr!("settings.speech.download")
                    } else {
                        tr!("common.retry")
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.with_chat(cx, |chat, cx| chat.download_speech_model(spec, window, cx));
                    }))
                    .into_any_element()
            }
            SpeechModelState::Checking
            | SpeechModelState::Installing
            | SpeechModelState::Removing
            | SpeechModelState::Unsupported => div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(match status {
                    SpeechModelState::Checking => tr!("settings.shared.checking"),
                    SpeechModelState::Installing => tr!("settings.speech.downloading"),
                    SpeechModelState::Unsupported => tr!("settings.speech.not_available"),
                    _ => tr!("settings.speech.removing"),
                })
                .into_any_element(),
            SpeechModelState::Installed => {
                let workspace = cx.weak_entity();
                let model_id = spec.id;
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .max_w_full()
                    .child(
                        Button::new(format!("settings-speech-use-{}", spec.id))
                            .small()
                            .label(if is_active {
                                tr!("settings.speech.active_2")
                            } else {
                                tr!("settings.speech.use")
                            })
                            .disabled(is_active)
                            .on_click(move |_, window, cx| {
                                let _ = workspace.update(cx, |this, cx| {
                                    this.with_chat(cx, |chat, cx| {
                                        chat.set_speech_model(model_id, window, cx);
                                    });
                                });
                            }),
                    )
                    .child(
                        Button::new(format!("settings-speech-remove-{}", spec.id))
                            .small()
                            .label(tr!("common.remove"))
                            .on_click(move |_, _, cx| SpeechModels::remove(spec, cx)),
                    )
                    .into_any_element()
            }
            SpeechModelState::RemovalFailed(_) => {
                Button::new(format!("settings-speech-retry-remove-{}", spec.id))
                    .small()
                    .label(tr!("common.retry"))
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
        let mut dictation = SettingsSection::new(
            tr_key!("settings.speech.dictation"),
            query,
            &["microphone", "transcribe"],
        );
        if dictation.query().is_empty() {
            dictation.child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(tr!("settings.speech.dictation_runs_on_your_computer_with")),
            );
        }
        dictation.row(
            tr_key!("settings.speech.dictation_language"),
            &["system language", "german", "english", "locale"],
            |label| {
                self.render_setting_row(
                    label,
                    tr!("settings.speech.whisper_detects_the_language_of_each"),
                    self.chat()
                        .render_dictation_language_menu(&self.chat_render_cx(cx)),
                    cx,
                )
            },
        );
        dictation.row(
            tr_key!("settings.speech.vocabulary"),
            &["words", "terms", "names", "spelling", "whisper prompt"],
            |label| {
                self.render_setting_row(
                    label,
                    tr!("settings.speech.names_and_technical_terms_whisper"),
                    setting_field(14.0, Input::new(&settings.speech_vocabulary_input)),
                    cx,
                )
            },
        );

        let mut models = SettingsSection::new(
            tr_key!("settings.speech.whisper_models"),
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

        settings_page([
            dictation.finish(muted),
            live_voice::render_section(self, query, cx),
        ])
    }

    /// One downloadable model with its state and action; also used by the setup wizard.
    pub(crate) fn render_speech_model_row(
        spec: &'static creso_speech::SpeechModelSpec,
        active_model: &str,
        cx: &Context<'_, Self>,
    ) -> Div {
        let status = cx.global::<SpeechModels>().status(spec.id).clone();
        let is_active = active_model == spec.id;
        let title = format!("{} · {}", spec.label, spec.size_label());
        let blurb = if is_active && matches!(status, SpeechModelState::Installed) {
            tr!(
                "settings.speech.active",
                blurb = creso_i18n::library_text(spec.blurb)
            )
        } else {
            creso_i18n::library_text(spec.blurb).to_owned()
        };

        let action = Self::model_action(spec, &status, is_active, cx);

        let theme = cx.theme();
        let text = div()
            .flex()
            .flex_col()
            .gap_0p5()
            .child(div().text_xs().text_color(theme.foreground).child(title))
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(blurb),
            );
        let mut row = div().flex().flex_col().gap_2().child(
            setting_row_layout(text, action)
                .px_2p5()
                .py_1p5()
                .rounded_md()
                .bg(theme.sidebar),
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
