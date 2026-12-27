//! Settings → Speech → Live voice: downloads and removes the voice of the phone app's Live.

use creso_speech::VOICE_MODEL_BYTES;
use gpui_kit::component::{ActiveTheme, Sizable, button::Button};
use gpui_kit::{Context, Div, IntoElement, ParentElement, Styled, div};

use crate::settings_modal::section::SettingsSection;
use crate::speech_models::{LIVE_VOICE, SpeechModelState, SpeechModels};
use crate::workspace::CresoWorkspace;

impl CresoWorkspace {
    pub(super) fn render_live_voice_section(
        &self,
        query: &str,
        cx: &Context<'_, Self>,
    ) -> Option<Div> {
        let mut section = SettingsSection::new(
            tr_key!("settings.speech.live_voice"),
            query,
            &["phone app", "conversation", "talk", "text to speech", "tts"],
        );
        section.row(
            tr_key!("settings.speech.voice_for_live"),
            &["download model", "speak", "remove"],
            |label| {
                let status = cx.global::<SpeechModels>().status(LIVE_VOICE);
                let about = if matches!(status, SpeechModelState::Unsupported) {
                    String::from(tr!("settings.speech.live_is_not_available_here"))
                } else {
                    let size = VOICE_MODEL_BYTES / 1_000_000;
                    tr!("settings.speech.speaks_answers_in_live", size = size)
                };
                let row = self.render_setting_row(label, about, live_voice_action(status, cx), cx);
                let (SpeechModelState::Failed(message) | SpeechModelState::RemovalFailed(message)) =
                    status
                else {
                    return row;
                };
                let error = div()
                    .text_xs()
                    .text_color(cx.theme().danger)
                    .child(message.clone());
                div().flex().flex_col().gap_2().child(row).child(error)
            },
        );
        section.finish(cx.theme().muted_foreground)
    }
}

fn live_voice_action(
    status: &SpeechModelState,
    cx: &Context<'_, CresoWorkspace>,
) -> gpui_kit::AnyElement {
    let note = match status {
        SpeechModelState::Checking => tr!("settings.shared.checking"),
        SpeechModelState::Installing => tr!("settings.speech.downloading"),
        SpeechModelState::Removing => tr!("settings.speech.removing"),
        SpeechModelState::Unsupported => tr!("settings.speech.not_available"),
        SpeechModelState::Available
        | SpeechModelState::Failed(_)
        | SpeechModelState::Installed
        | SpeechModelState::RemovalFailed(_) => {
            let removes = matches!(
                status,
                SpeechModelState::Installed | SpeechModelState::RemovalFailed(_)
            );
            let label = match status {
                SpeechModelState::Available => tr!("settings.speech.download"),
                SpeechModelState::Installed => tr!("common.remove"),
                _ => tr!("common.retry"),
            };
            return Button::new("settings-speech-live-voice")
                .small()
                .label(label)
                .on_click(move |_, _, cx| {
                    if removes {
                        SpeechModels::remove_live_voice(cx);
                    } else {
                        SpeechModels::install_live_voice(cx);
                    }
                })
                .into_any_element();
        }
    };
    div()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(note)
        .into_any_element()
}
