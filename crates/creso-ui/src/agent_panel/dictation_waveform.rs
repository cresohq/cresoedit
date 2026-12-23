//! Live dictation waveform isolated from the agent panel view tree.
//!
//! [`SpeechWaveform`] requests an animation frame while capturing. That must not
//! rebuild the cached agent panel (dock or fullscreen): embed this entity with
//! [`Entity::cached`](gpui_kit::Entity::cached) at a definite size so GPUI can
//! splice only this subtree. Without caching, nested dirty views force the
//! panel to rebuild and composer hover/tooltips flicker.

use std::time::Instant;

use creso_media::format_timestamp;
use gpui_kit::component::speech::{SpeechState, SpeechStatus, SpeechWaveform};
use gpui_kit::component::{ActiveTheme, Sizable};
use gpui_kit::{Context, Entity, IntoElement, ParentElement, Render, Styled, Window, div};

/// Renders the scrolling level bars and the recorded time for the shared [`SpeechState`].
pub(super) struct DictationWaveformView {
    speech: Entity<SpeechState>,
    /// When the microphone started delivering audio.
    recording_since: Option<Instant>,
}

impl DictationWaveformView {
    pub(super) const fn new(speech: Entity<SpeechState>) -> Self {
        Self {
            speech,
            recording_since: None,
        }
    }

    pub(super) fn set_speech(&mut self, speech: Entity<SpeechState>, cx: &mut Context<'_, Self>) {
        self.speech = speech;
        self.recording_since = None;
        cx.notify();
    }

    /// Starts the clock with the recording and resets it afterwards.
    pub(super) fn set_status(&mut self, status: SpeechStatus, cx: &mut Context<'_, Self>) {
        self.recording_since = (status == SpeechStatus::Recording).then(Instant::now);
        cx.notify();
    }
}

impl Render for DictationWaveformView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        render_span!("DictationWaveformView");
        let elapsed = self.recording_since.map_or_default(|since| since.elapsed());
        // Layout size comes from the parent's `.cached(...)` style; fill it.
        // SpeechWaveform reads `speech` under this view's identity.
        div()
            .size_full()
            .flex()
            .items_center()
            .gap_2()
            .px_1()
            .child(
                // `small` keeps the bars thin and close together; the height is the row's.
                SpeechWaveform::new(&self.speech)
                    .small()
                    .flex_1()
                    .min_w_0()
                    .h_full(),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_xs()
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_color(cx.theme().muted_foreground)
                    .child(format_timestamp(elapsed)),
            )
    }
}

/// Status the composer mirrors so it never `read`s [`SpeechState`]
/// during panel render (which would subscribe the whole panel to level ticks).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SpeechUiSnapshot {
    pub(super) status: SpeechStatus,
}

impl SpeechUiSnapshot {
    pub(super) fn from_state(speech: &SpeechState) -> Self {
        Self {
            status: speech.status(),
        }
    }
}

/// Next snapshot after a [`SpeechState`] notify, plus whether the panel UI changed.
pub(super) fn speech_ui_after_notify(
    previous: SpeechUiSnapshot,
    speech: &SpeechState,
) -> (SpeechUiSnapshot, bool) {
    let next = SpeechUiSnapshot::from_state(speech);
    let changed = next != previous;
    (next, changed)
}

#[cfg(test)]
mod tests {
    use gpui_kit::component::speech::SpeechStatus;

    use super::SpeechUiSnapshot;

    #[test]
    fn equal_snapshots_mean_level_ticks_can_skip_panel_notify() {
        let recording = SpeechUiSnapshot {
            status: SpeechStatus::Recording,
        };
        assert_eq!(
            recording,
            SpeechUiSnapshot {
                status: SpeechStatus::Recording,
            }
        );
    }

    #[test]
    fn status_transitions_differ_so_the_panel_must_notify() {
        let idle = SpeechUiSnapshot {
            status: SpeechStatus::Idle,
        };
        let capturing = SpeechUiSnapshot {
            status: SpeechStatus::Connecting,
        };
        assert_ne!(idle, capturing);
        assert_ne!(
            capturing,
            SpeechUiSnapshot {
                status: SpeechStatus::Stopping,
            }
        );
    }
}
