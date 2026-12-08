use super::{FRAME_LEN, is_silent};

const RATE: usize = 16_000;

/// Deterministic pseudo-random noise in `-amplitude..=amplitude`.
fn noise(len: usize, amplitude: i16, seed: u32) -> Vec<i16> {
    let mut state = seed;
    let span = i32::from(amplitude) * 2 + 1;
    (0..len)
        .map(|_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let value = i32::try_from(state >> 8).unwrap_or(0) % span - i32::from(amplitude);
            i16::try_from(value).unwrap_or(0)
        })
        .collect()
}

/// A square-ish "voice" tone at roughly 200 Hz with the given peak amplitude.
fn tone(len: usize, amplitude: i16) -> Vec<i16> {
    (0..len)
        .map(|index| {
            if (index / 40) % 2 == 0 {
                amplitude
            } else {
                -amplitude
            }
        })
        .collect()
}

fn mix(base: &mut [i16], offset: usize, add: &[i16]) {
    for (slot, value) in base.iter_mut().skip(offset).zip(add) {
        *slot = slot.saturating_add(*value);
    }
}

#[test]
fn empty_and_all_zero_takes_are_silent() {
    assert!(is_silent(&[]));
    assert!(is_silent(&vec![0; RATE * 3]));
}

#[test]
fn low_level_noise_is_silent() {
    // About -50 dBFS of hiss over three seconds.
    assert!(is_silent(&noise(RATE * 3, 150, 7)));
}

#[test]
fn steady_background_noise_above_the_absolute_floor_is_silent() {
    // A loud fan: well above the absolute floor but with no louder part.
    assert!(is_silent(&noise(RATE * 3, 2_000, 11)));
}

#[test]
fn dc_offset_alone_is_silent() {
    assert!(is_silent(&vec![4_000; RATE * 2]));
}

#[test]
fn a_short_click_is_silent() {
    let mut take = noise(RATE * 2, 100, 3);
    mix(&mut take, RATE, &tone(FRAME_LEN * 2, 20_000));
    assert!(is_silent(&take));
}

#[test]
fn a_loud_section_is_speech() {
    let mut take = noise(RATE * 3, 150, 5);
    // A short word ("yes") of about 300 ms in the middle of the take.
    mix(&mut take, RATE, &tone(RATE * 3 / 10, 3_000));
    assert!(!is_silent(&take));
}

#[test]
fn a_word_over_background_noise_is_speech() {
    let mut take = noise(RATE * 3, 1_000, 9);
    mix(&mut take, RATE, &tone(RATE * 3 / 10, 6_000));
    assert!(!is_silent(&take));
}

#[test]
fn a_short_take_that_is_all_speech_is_speech() {
    // 300 ms of speech with no quiet part around it.
    assert!(!is_silent(&tone(RATE * 3 / 10, 3_000)));
}

#[test]
fn a_softly_spoken_word_is_speech() {
    // About -40 dBFS: a quiet word on a microphone set low.
    let mut take = noise(RATE * 2, 60, 13);
    mix(&mut take, RATE / 2, &tone(RATE / 4, 330));
    assert!(!is_silent(&take));
}
