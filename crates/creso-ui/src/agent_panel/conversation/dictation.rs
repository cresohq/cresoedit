//! Dictation in the composer: the microphone and model menu, and the recording bar that takes
//! the place of the composer's bottom row while a dictation runs.

use crate::agent_panel::AgentPanelView;
use crate::speech_models::{DictationModel, SpeechModelState, SpeechModels};
use creso_speech::SPEECH_MODELS;
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::{
    ActiveTheme, Icon, Sizable,
    button::{Button, ButtonVariants},
    menu::{DropdownMenu, PopupMenuItem},
    speech::{SpeechState, SpeechStatus},
};
use gpui_kit::{Context, Div, IntoElement, ParentElement, StyleRefinement, Styled, div, px};

/// Height of the waveform and the texts that take its place.
const BAR_HEIGHT: f32 = 20.;

impl AgentPanelView {
    /// The microphone and the model menu, while nothing is recorded.
    pub(super) fn render_dictation_controls(&self, cx: &Context<'_, Self>) -> Div {
        let model = cx
            .global::<SpeechModels>()
            .dictation_model(&self.state.config.speech_model);
        let label = match model {
            DictationModel::Missing => "Download a Whisper model in Settings",
            DictationModel::Downloading => "Downloading the Whisper model…",
            DictationModel::Ready(_) | DictationModel::Checking => "Start dictation",
        };
        let model = match model {
            DictationModel::Ready(id) => id,
            _ => &self.state.config.speech_model,
        };
        div()
            .flex()
            .items_center()
            .gap_1()
            .child(self.render_dictation_toggle(Icon::new(LucideIcon::Mic), label))
            .child(self.render_dictation_model_menu(model))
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
                "Stop and transcribe",
            ),
            // Whisper reports `Recording` once the microphone delivers audio.
            SpeechStatus::Connecting | SpeechStatus::Idle => (
                bar.child(recording_status("Starting microphone…", cx)),
                "Stop and transcribe",
            ),
            SpeechStatus::Stopping => (
                bar.child(recording_status("Transcribing…", cx)),
                "Transcribing…",
            ),
        };
        bar.child(
            Button::new("agent-dictation-cancel")
                .xsmall()
                .ghost()
                .icon(Icon::new(LucideIcon::X).xsmall())
                .tooltip("Discard dictation")
                .accessibility_label("Discard dictation")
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

    fn render_dictation_model_menu(&self, active_model: &str) -> impl IntoElement {
        let workspace = self.workspace.clone();
        let active_model = active_model.to_owned();
        let model_label = SPEECH_MODELS
            .iter()
            .find(|spec| spec.id == active_model)
            .map_or("Model", |spec| spec.label);
        Button::new("agent-dictation-model")
            .xsmall()
            .ghost()
            .label(model_label)
            .tooltip("Choose Whisper model")
            .dropdown_menu(move |mut menu, _, cx| {
                for spec in SPEECH_MODELS {
                    let workspace = workspace.clone();
                    let checked = spec.id == active_model;
                    let label = match cx.global::<SpeechModels>().status(spec.id) {
                        SpeechModelState::Installed => {
                            format!("{} · {}", spec.label, spec.size_label())
                        }
                        SpeechModelState::Checking => spec.label.to_owned(),
                        _ => format!("{} · Download in Settings", spec.label),
                    };
                    menu = menu.item(PopupMenuItem::new(label).checked(checked).on_click(
                        move |_, window, cx| {
                            let _ = workspace.update(cx, |this, cx| {
                                this.choose_local_speech_model(spec.id, window, cx);
                            });
                        },
                    ));
                }
                menu
            })
            .on_open_change(|open, _, cx| {
                if *open {
                    drop(SpeechModels::ensure_probed(cx));
                }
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
