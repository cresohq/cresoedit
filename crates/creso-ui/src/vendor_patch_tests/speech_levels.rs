//! Tests of the level scaling patch in `kit/creso-kit-component` (`speech/level.rs`).
//!
//! The dictation waveform scales its bars to the loudest recent level, so a quiet headset
//! microphone fills the waveform while you speak instead of barely moving it. It also keeps
//! enough levels to fill the row of a fullscreen chat on a wide display.

use std::time::Duration;

use creso_kit::TestAppContext;

use super::speech_tail::{push_samples, started};

/// Samples of one level at the default 16 kHz mono capture (80 ms).
const LEVEL: usize = 1_280;

/// A square wave at `amplitude`, `levels` levels long: its RMS equals the amplitude.
fn tone(amplitude: i16, levels: usize) -> Vec<i16> {
    (0..LEVEL * levels)
        .map(|ix| if ix % 2 == 0 { amplitude } else { -amplitude })
        .collect()
}

fn levels(
    state: &creso_kit::Entity<creso_kit::component::speech::SpeechState>,
    cx: &TestAppContext,
) -> Vec<f32> {
    state.read_with(cx, |state, _| state.levels().collect())
}

#[creso_kit::test]
fn a_quiet_microphone_still_fills_the_waveform(cx: &mut TestAppContext) {
    let (state, _, input) = started(Duration::ZERO, cx);
    // About -35 dBFS, normal speech into a headset: 0.3 on the plain dB scale.
    push_samples(&input, tone(582, 10), cx);
    let last = levels(&state, cx).last().copied().unwrap_or_default();
    assert!(last > 0.8, "{last}");
}

#[creso_kit::test]
fn a_loud_microphone_keeps_its_quieter_parts_lower(cx: &mut TestAppContext) {
    let (state, _, input) = started(Duration::ZERO, cx);
    push_samples(&input, tone(16_000, 10), cx);
    push_samples(&input, tone(1_600, 10), cx);
    let levels = levels(&state, cx);
    let loud = levels.get(9).copied().unwrap_or_default();
    let quiet = levels.get(19).copied().unwrap_or_default();
    assert!(loud > 0.99, "{loud}");
    assert!((0.3..0.8).contains(&quiet), "{quiet}");
}

#[creso_kit::test]
fn silence_stays_flat(cx: &mut TestAppContext) {
    let (state, _, input) = started(Duration::ZERO, cx);
    // -60 dBFS room noise, below the noise floor.
    push_samples(&input, tone(32, 10), cx);
    assert!(levels(&state, cx).iter().all(|level| *level == 0.0));
}

#[creso_kit::test]
fn a_long_dictation_fills_a_wide_fullscreen_composer(cx: &mut TestAppContext) {
    /// Bar and gap of the composer's small waveform, in logical pixels.
    const PITCH: usize = 7;
    /// A maximized window on a 5K display at 100 % scaling.
    const WIDEST: usize = 5_120;

    let (state, _, input) = started(Duration::ZERO, cx);
    push_samples(&input, tone(582, WIDEST / PITCH + 1), cx);
    let drawn = levels(&state, cx).len() * PITCH;
    assert!(drawn >= WIDEST, "{drawn}");
}
