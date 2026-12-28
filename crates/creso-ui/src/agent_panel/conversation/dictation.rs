//! Dictation in the composer: the microphone, and the recording bar that takes
//! the place of the composer's bottom row while a dictation runs.

use crate::agent_panel::AgentPanelView;
use crate::speech_models::{DictationModel, SpeechModels};
use creso_kit::assets::IconName as LucideIcon;
use creso_kit::component::{
    ActiveTheme, Icon, Sizable,
    button::{Button, ButtonVariants},
    speech::{SpeechState, SpeechStatus},
};
use creso_kit::{Context, Div, ParentElement, StyleRefinement, Styled, div, px};

/// Height of the waveform and the texts that take its place.
const BAR_HEIGHT: f32 = 20.;

impl AgentPanelView {
    /// The microphone, while nothing is recorded. The Whisper model is chosen in Settings.
    pub(super) fn render_dictation_controls(&self, cx: &Context<'_, Self>) -> Button {
        let model = cx
            .global::<SpeechModels>()
            .dictation_model(&self.state.config.speech_model);
        let label = match model {
            DictationModel::Missing => tr!("agents.dictation.download_a_whisper_model_in_settings"),
            DictationModel::Downloading => tr!("agents.dictation.downloading_the_whisper_model"),
            DictationModel::Ready(_) | DictationModel::Checking => {
                tr!("agents.dictation.start_dictation")
            }
        };
        self.render_dictation_toggle(Icon::new(LucideIcon::Mic), label)
    }

    /// Live waveform with the recorded time, then discard and finish next to each other on the
    /// right, where the send button follows (the caller adds it).
    pub(super) fn render_recording_bar(&self, cx: &Context<'_, Self>) -> Div {
        // Use the mirrored snapshot — never `speech_state.read` here, or level
        // ticks / waveform animation frames dirty the whole panel and flicker hover.
        let status = self.speech_ui.status;
        let speech = self.state.speech_state.clone();
        let bar = div().flex().flex_row().items_center().gap_1();
        let (bar, label) = match status {
            // Must be `.cached` with a definite size: the agent panel itself is
            // cached, and GPUI only splices nested dirty views without rebuilding
            // the panel when those nested views are cached too. Without this,
            // waveform animation frames rebuild the whole fullscreen composer
            // and hover/tooltips flicker.
            SpeechStatus::Recording => (
                bar.child(
                    self.dictation_waveform.clone().cached(
                        StyleRefinement::default()
                            .flex_1()
                            .min_w_0()
                            .h(px(BAR_HEIGHT)),
                    ),
                ),
                tr!("agents.dictation.stop_and_transcribe"),
            ),
            // Whisper reports `Recording` once the microphone delivers audio.
            SpeechStatus::Connecting | SpeechStatus::Idle => (
                bar.child(recording_status(
                    tr!("agents.dictation.starting_microphone"),
                    cx,
                )),
                tr!("agents.dictation.stop_and_transcribe"),
            ),
            SpeechStatus::Stopping => (
                bar.child(recording_status(tr!("agents.dictation.transcribing"), cx)),
                tr!("agents.dictation.transcribing"),
            ),
        };
        bar.child(
            Button::new("agent-dictation-cancel")
                .xsmall()
                .ghost()
                .icon(Icon::new(LucideIcon::X).xsmall())
                .tooltip(tr!("agents.dictation.discard_dictation"))
                .accessibility_label(tr!("agents.dictation.discard_dictation"))
                .on_click(move |_, _, cx| speech.update(cx, SpeechState::cancel)),
        )
        .child(
            // Red, because the square that stops the agent's turn can be in the same row.
            self.render_dictation_toggle(
                Icon::new(LucideIcon::Square).text_color(cx.theme().danger),
                label,
            )
            .loading(status == SpeechStatus::Stopping),
        )
    }

    fn render_dictation_toggle(&self, icon: Icon, label: &'static str) -> Button {
        let workspace = self.workspace.clone();
        Button::new("agent-dictation-record")
            .xsmall()
            .ghost()
            .icon(icon.xsmall())
            .tooltip(label)
            .accessibility_label(label)
            .on_click(move |_, window, cx| {
                let _ = workspace.update(cx, |this, cx| {
                    this.toggle_dictation(window, cx);
                });
            })
    }
}

/// Text in the waveform's place while there is nothing to draw.
fn recording_status(text: &'static str, cx: &Context<'_, AgentPanelView>) -> Div {
    div()
        .flex()
        .flex_1()
        .min_w_0()
        .h(px(BAR_HEIGHT))
        .items_center()
        .px_1()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(text)
}
