//! Settings → Speech → Voice: downloads and removes the voice of CresoEdit, and turns on reading
//! replies aloud.

use creso_speech::VOICE_MODEL_BYTES;
use gpui_kit::component::{ActiveTheme, Disableable, Sizable, button::Button, switch::Switch};
use gpui_kit::{Context, Div, IntoElement, ParentElement, Styled, div};

use crate::settings_modal::section::SettingsSection;
use crate::speech_models::{LIVE_VOICE, SpeechModelState, SpeechModels};
use crate::workspace::CresoWorkspace;

pub(super) fn render_section(
    ws: &CresoWorkspace,
    query: &str,
    cx: &Context<'_, CresoWorkspace>,
) -> Option<Div> {
    let mut section = SettingsSection::new(
        tr_key!("settings.speech.voice"),
        query,
        &[
            "live voice",
            "phone app",
            "conversation",
            "talk",
            "text to speech",
            "tts",
        ],
    );
    section.row(
        tr_key!("settings.speech.voice_for_live_and_reading_aloud"),
        &["download model", "speak", "remove"],
        |label| {
            let status = cx.global::<SpeechModels>().status(LIVE_VOICE);
            let about = if matches!(status, SpeechModelState::Unsupported) {
                String::from(tr!("settings.speech.no_voice_for_this_computer"))
            } else {
                let size = VOICE_MODEL_BYTES / 1_000_000;
                tr!(
                    "settings.speech.speaks_answers_in_live_and_reads",
                    size = size
                )
            };
            let row = ws.render_setting_row(label, about, live_voice_action(status, cx), cx);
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
    section.row(
        tr_key!("settings.shared.read_replies_aloud"),
        &["speaker", "listen", "button", "chat", "message"],
        |label| read_aloud_row(ws, label, cx),
    );
    section.finish(cx.theme().muted_foreground)
}

fn read_aloud_row(
    ws: &CresoWorkspace,
    label: &'static str,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    let status = cx.global::<SpeechModels>().status(LIVE_VOICE);
    let switch = Switch::new("settings-speech-read-aloud")
        .small()
        .checked(ws.config.read_aloud)
        // A setting shared from another computer can still be turned off here.
        .disabled(matches!(status, SpeechModelState::Unsupported) && !ws.config.read_aloud)
        .accessibility_label(String::from(label))
        .on_change(cx.listener(|this, enabled, _, cx| {
            if this.config.read_aloud != *enabled {
                this.config.read_aloud = *enabled;
                this.persist_config_async(cx);
                cx.notify();
            }
        }));
    ws.render_setting_row(
        label,
        tr!("settings.speech.adds_a_button_to_replies"),
        switch,
        cx,
    )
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
