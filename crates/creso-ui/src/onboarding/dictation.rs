//! The wizard's optional dictation step: download a Whisper model, so the microphone in agent
//! chats works right away. Downloads start at once and go on after the wizard closes.

use creso_kit::component::ActiveTheme;
use creso_kit::{Context, Div, ParentElement, Styled, div};
use creso_speech::SPEECH_MODELS;

use crate::workspace::CresoWorkspace;

/// The step's content: one row per model, `selected` being the one dictation uses.
pub(super) fn render_step(selected: &str, cx: &Context<'_, CresoWorkspace>) -> Div {
    let theme = cx.theme();
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .text_lg()
                .font_weight(creso_kit::FontWeight::SEMIBOLD)
                .text_color(theme.foreground)
                .child(tr!("onboarding.dictation.dictate_your_prompts")),
        )
        .child(
            div()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(tr!(
                    "onboarding.dictation.optional_download_a_whisper_model_to"
                )),
        )
        .children(
            SPEECH_MODELS
                .iter()
                .map(|spec| CresoWorkspace::render_speech_model_row(spec, selected, cx)),
        )
}
