//! Live dictation waveform isolated from the agent panel view tree.
//!
//! [`SpeechWaveform`] requests an animation frame while capturing. That must not
//! rebuild the cached agent panel (dock or fullscreen): embed this entity with
//! [`Entity::cached`](gpui_kit::Entity::cached) at a definite size so GPUI can
//! splice only this subtree. Without caching, nested dirty views force the
//! panel to rebuild and composer hover/tooltips flicker.

use gpui_kit::component::Sizable;
use gpui_kit::component::speech::{SpeechState, SpeechStatus, SpeechWaveform};
use gpui_kit::{App, Context, Entity, IntoElement, ParentElement, Render, Styled, Window, div};

/// Renders the liquid waveform for the shared [`SpeechState`].
pub(super) struct DictationWaveformView {
    speech: Entity<SpeechState>,
}

impl DictationWaveformView {
    pub(super) const fn new(speech: Entity<SpeechState>) -> Self {
        Self { speech }
    }

    pub(super) fn set_speech(&mut self, speech: Entity<SpeechState>, cx: &mut Context<'_, Self>) {
        self.speech = speech;
        cx.notify();
    }
}

impl Render for DictationWaveformView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<'_, Self>) -> impl IntoElement {
        render_span!("DictationWaveformView");
        // Layout size comes from the parent's `.cached(...)` style; fill it.
        // SpeechWaveform reads `speech` under this view's identity.
        div().size_full().child(
            SpeechWaveform::new(&self.speech)
                .liquid()
                .xsmall()
                .size_full(),
        )
    }
}

/// Status/availability the composer mirrors so it never `read`s [`SpeechState`]
/// during panel render (which would subscribe the whole panel to level ticks).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SpeechUiSnapshot {
    pub(super) status: SpeechStatus,
    pub(super) available: bool,
}

impl SpeechUiSnapshot {
    pub(super) fn from_state(speech: &SpeechState, cx: &App) -> Self {
        Self {
            status: speech.status(),
            available: speech.status().is_active() || speech.is_available(cx),
        }
    }
}

/// Next snapshot after a [`SpeechState`] notify, plus whether the panel UI changed.
pub(super) fn speech_ui_after_notify(
    previous: SpeechUiSnapshot,
    speech: &SpeechState,
    cx: &App,
) -> (SpeechUiSnapshot, bool) {
    let next = SpeechUiSnapshot::from_state(speech, cx);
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
            available: true,
        };
        assert_eq!(
            recording,
            SpeechUiSnapshot {
                status: SpeechStatus::Recording,
                available: true,
            }
        );
    }

    #[test]
    fn status_transitions_differ_so_the_panel_must_notify() {
        let idle = SpeechUiSnapshot {
            status: SpeechStatus::Idle,
            available: true,
        };
        let capturing = SpeechUiSnapshot {
            status: SpeechStatus::Connecting,
            available: true,
        };
        assert_ne!(idle, capturing);
        assert_ne!(
            capturing,
            SpeechUiSnapshot {
                status: SpeechStatus::Stopping,
                available: true,
            }
        );
    }
}
