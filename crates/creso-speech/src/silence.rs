//! Cheap energy check that decides whether a dictation take holds any speech.
//!
//! Runs before Whisper so silent takes skip loading and running the model.
//! Whisper hallucinates phrases like "you" on silent audio, so skipping it also
//! keeps those phrases out of the composer.

/// Samples per analysis frame: 20 ms at 16 kHz.
const FRAME_LEN: usize = 320;

/// Minimum frame RMS for speech, as a fraction of full scale (about -48 dBFS).
///
/// Room silence on a quiet microphone sits below this; normal speech sits
/// 20–30 dB above it, so a softly spoken word still passes.
const MIN_SPEECH_RMS: f64 = 0.004 * 32768.0;

/// A frame counts as voiced only when it is this many times louder (RMS) than
/// the take's noise floor (about 6 dB), so steady background noise is not speech.
const NOISE_FLOOR_RATIO: f64 = 2.0;

/// Percentile of frame loudness used as the take's noise floor.
const NOISE_FLOOR_PERCENTILE: usize = 10;

/// Takes shorter than this many frames (0.5 s) skip the noise floor: a short
/// take may be speech from start to end and has no quiet part to measure.
const MIN_FRAMES_FOR_NOISE_FLOOR: usize = 25;

/// Voiced frames a take needs to count as speech (80 ms in total).
///
/// A short spoken word ("yes", "ja") lasts several times this; a key click or a
/// microphone pop lasts one or two frames.
const MIN_VOICED_FRAMES: usize = 4;

/// Returns `true` when the 16 kHz mono PCM holds no speech worth transcribing.
///
/// Splits the take into 20 ms frames and counts the frames that are both above
/// an absolute loudness floor and clearly louder than the take's own noise
/// floor. Too few such frames means silence or steady background noise.
pub(crate) fn is_silent(samples: &[i16]) -> bool {
    let energies: Vec<f64> = samples.chunks(FRAME_LEN).map(frame_mean_square).collect();
    let floor = noise_floor(&energies);
    let threshold =
        (MIN_SPEECH_RMS * MIN_SPEECH_RMS).max(floor * NOISE_FLOOR_RATIO * NOISE_FLOOR_RATIO);
    let voiced = energies
        .iter()
        .filter(|energy| **energy >= threshold)
        .count();
    voiced < MIN_VOICED_FRAMES
}

/// Mean square of a frame with its DC offset removed (squared RMS).
fn frame_mean_square(frame: &[i16]) -> f64 {
    if frame.is_empty() {
        return 0.0;
    }
    let len = f64::from(u32::try_from(frame.len()).unwrap_or(u32::MAX));
    let (sum, sum_sq) = frame.iter().fold((0.0, 0.0), |(sum, sum_sq), sample| {
        let value = f64::from(*sample);
        (sum + value, value.mul_add(value, sum_sq))
    });
    let mean = sum / len;
    mean.mul_add(-mean, sum_sq / len).max(0.0)
}

/// Mean square energy at [`NOISE_FLOOR_PERCENTILE`], or `0.0` for short takes.
fn noise_floor(energies: &[f64]) -> f64 {
    if energies.len() < MIN_FRAMES_FOR_NOISE_FLOOR {
        return 0.0;
    }
    let mut sorted = energies.to_vec();
    let index = sorted.len() * NOISE_FLOOR_PERCENTILE / 100;
    let (_, floor, _) = sorted.select_nth_unstable_by(index, f64::total_cmp);
    *floor
}

#[cfg(test)]
mod tests;
