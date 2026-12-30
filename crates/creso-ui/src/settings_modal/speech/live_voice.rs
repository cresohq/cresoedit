//! Settings → Speech → Voice: downloads and removes the voice of CresoEdit, and turns on reading
//! replies aloud.

use creso_kit::component::{ActiveTheme, Disableable, Sizable, button::Button, switch::Switch};
use creso_kit::{Context, Div, IntoElement, ParentElement, Styled, div};
use creso_speech::{VOICE_MODEL_BYTES, VOICES};

use crate::settings_modal::section::SettingsSection;
use crate::workspace::CresoWorkspace;
use creso_ui_chat::speech_models::{LIVE_VOICE, SpeechModelState, SpeechModels};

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
        |label| live_voice_row(ws, label, cx),
    );
    section.row(
        tr_key!("settings.shared.read_replies_aloud"),
        &["speaker", "listen", "button", "chat", "message"],
        |label| read_aloud_row(ws, label, cx),
    );
    section.row(
        tr_key!("settings.shared.speaking_voice"),
        &["speaker", "sound", "live", "read aloud"],
        |label| {
            let known = ws
                .config
                .voice
                .as_deref()
                .filter(|name| VOICES.contains(name));
            let selected = known
                .or_else(|| VOICES.first().copied())
                .unwrap_or_default();
            let menu = CresoWorkspace::choice_menu(
                "settings-speech-voice-name",
                VOICES
                    .iter()
                    .map(|name| ((*name).to_owned(), voice_label(name)))
                    .collect(),
                selected,
                cx,
                |this, chosen, _, cx| {
                    if this.config.voice.as_ref() != Some(&chosen) {
                        this.config.voice = Some(chosen);
                        this.persist_config_async(cx);
                        cx.notify();
                    }
                },
            );
            let about = tr!("settings.speech.who_speaks_in_live_and_reads");
            ws.render_setting_row(label, about, menu, cx)
        },
    );
    section.row(
        tr_key!("settings.shared.speaking_speed"),
        &["faster", "slower", "rate", "tempo", "live", "read aloud"],
        |label| {
            let speed = ws.config.voice_speed;
            let selected = speed.to_string();
            let menu = CresoWorkspace::choice_menu(
                "settings-speech-voice-speed",
                speed_choices(speed),
                &selected,
                cx,
                |this, chosen, _, cx| {
                    if let Ok(speed) = chosen.parse()
                        && this.config.voice_speed != speed
                    {
                        this.config.voice_speed = speed;
                        this.persist_config_async(cx);
                        cx.notify();
                    }
                },
            );
            let about = tr!("settings.speech.how_fast_the_voice_talks");
            ws.render_setting_row(label, about, menu, cx)
        },
    );
    section.finish(cx.theme().muted_foreground)
}

/// `uncle_fu` as `Uncle Fu`.
fn voice_label(name: &str) -> String {
    let words = name.split('_').map(|word| {
        let mut letters = word.chars();
        letters
            .next()
            .map_or_default(|first| first.to_uppercase().chain(letters).collect::<String>())
    });
    words.collect::<Vec<_>>().join(" ")
}

/// The speeds to choose from as value and label, with `current` when the config has another one.
fn speed_choices(current: u16) -> Vec<(String, String)> {
    let mut speeds = vec![75, 90, 100, 110, 125, 150, 175, 200];
    if let Err(place) = speeds.binary_search(&current) {
        speeds.insert(place, current);
    }
    speeds
        .into_iter()
        .map(|speed| (speed.to_string(), format!("{speed} %")))
        .collect()
}

/// The voice with its size, state, and action; also used by the setup wizard.
pub(crate) fn live_voice_row(
    ws: &CresoWorkspace,
    label: impl Into<String>,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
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
    let (SpeechModelState::Failed(message) | SpeechModelState::RemovalFailed(message)) = status
    else {
        return row;
    };
    let error = div()
        .text_xs()
        .text_color(cx.theme().danger)
        .child(message.clone());
    div().flex().flex_col().gap_2().child(row).child(error)
}

/// The switch for the speaker button of replies; also used by the setup wizard.
pub(crate) fn read_aloud_row(
    ws: &CresoWorkspace,
    label: &'static str,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    let status = cx.global::<SpeechModels>().status(LIVE_VOICE);
    ws.render_switch_row(
        label,
        tr!("settings.speech.adds_a_button_to_replies"),
        // A setting shared from another computer can still be turned off here.
        Switch::new("settings-speech-read-aloud")
            .checked(ws.config.read_aloud)
            .disabled(matches!(status, SpeechModelState::Unsupported) && !ws.config.read_aloud),
        cx,
        |this, enabled, cx| {
            if this.config.read_aloud != enabled {
                this.config.read_aloud = enabled;
                this.persist_config_async(cx);
                cx.notify();
            }
        },
    )
}

fn live_voice_action(
    status: &SpeechModelState,
    cx: &Context<'_, CresoWorkspace>,
) -> creso_kit::AnyElement {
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

#[cfg(test)]
mod tests {
    use super::{speed_choices, voice_label};

    #[test]
    fn voices_have_readable_names() {
        assert_eq!(voice_label("serena"), "Serena");
        assert_eq!(voice_label("ono_anna"), "Ono Anna");
    }

    #[test]
    fn a_speed_from_the_config_is_among_the_choices() {
        assert_eq!(speed_choices(100).len(), 8);
        let choices = speed_choices(130);
        assert_eq!(choices.len(), 9);
        assert_eq!(choices.get(5), Some(&("130".into(), "130 %".into())));
    }
}
