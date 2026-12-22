//! The wizard's optional dictation step: download a Whisper model, so the microphone in agent
//! chats works right away. Downloads start at once and go on after the wizard closes.

use creso_speech::SPEECH_MODELS;
use gpui_kit::component::ActiveTheme;
use gpui_kit::{Context, Div, ParentElement, Styled, div};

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
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .text_color(theme.foreground)
                .child("Dictate your prompts"),
        )
        .child(div().text_sm().text_color(theme.muted_foreground).child(
            "Optional: download a Whisper model to speak to your agents. It runs offline on your computer. The download goes on while you continue, and you can change it later in Settings → Speech.",
        ))
        .children(
            SPEECH_MODELS
                .iter()
                .map(|spec| CresoWorkspace::render_speech_model_row(spec, selected, cx)),
        )
}
