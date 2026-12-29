//! The wizard's optional step for reading replies aloud: the same switch and voice download as in
//! Settings → Speech. Nothing is chosen in advance, and a download goes on after the wizard closes.

use creso_kit::component::ActiveTheme;
use creso_kit::{Context, Div, ParentElement, Styled, div};

use crate::settings_modal::{live_voice_row, read_aloud_row};
use crate::workspace::CresoWorkspace;
use creso_ui_chat::speech_models::{LIVE_VOICE, SpeechModelState, SpeechModels};

pub(super) fn render_step(ws: &CresoWorkspace, cx: &Context<'_, CresoWorkspace>) -> Div {
    let theme = cx.theme();
    let mut voice = String::from(tr!("settings.speech.voice_for_live_and_reading_aloud"));
    // The action of an installed voice is only "Remove", which alone does not say what is there.
    if *cx.global::<SpeechModels>().status(LIVE_VOICE) == SpeechModelState::Installed {
        voice = format!("{voice} · {}", tr!("onboarding.shared.installed"));
    }
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .text_lg()
                .font_weight(creso_kit::FontWeight::SEMIBOLD)
                .text_color(theme.foreground)
                .child(tr!("onboarding.read_aloud.listen_to_replies")),
        )
        .child(
            div()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(tr!(
                    "onboarding.read_aloud.optional_finished_replies_get_a_speaker"
                )),
        )
        .child(read_aloud_row(
            ws,
            tr!("settings.shared.read_replies_aloud"),
            cx,
        ))
        .child(live_voice_row(ws, voice, cx))
}
