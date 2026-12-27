use proptest::prelude::*;

use super::{SharedTempo, Stretch, Tempo};

/// One second of a tone like a voice: saw teeth of 120 samples, which is 200 Hz.
fn tone() -> Vec<u8> {
    (0..24_000_i16)
        .flat_map(|at| ((at % 120 - 60) * 100).to_le_bytes())
        .collect()
}

fn stretched(sound: &[u8], percent: u16, chunk: usize) -> Vec<u8> {
    let mut stretch = Stretch::new(Tempo::new(percent));
    let mut made = Vec::new();
    for chunk in sound.chunks(chunk) {
        made.extend(stretch.push(chunk));
    }
    made.extend(stretch.finish());
    made
}

/// How often the tone starts a new saw tooth.
fn teeth(sound: &[u8]) -> usize {
    let samples: Vec<i16> = sound
        .as_chunks::<2>()
        .0
        .iter()
        .copied()
        .map(i16::from_le_bytes)
        .collect();
    samples
        .iter()
        .zip(samples.iter().skip(1))
        .filter(|(one, next)| **one > 3000 && **next < -3000)
        .count()
}

#[test]
fn the_normal_tempo_changes_nothing() {
    assert_eq!(stretched(&tone(), 100, 333), tone());
}

#[test]
fn the_length_changes_and_the_pitch_stays() {
    for percent in [50, 75, 125, 150, 200] {
        let made = stretched(&tone(), percent, 8192);
        let seconds = 100.0 / f64::from(percent);
        assert_eq!(made.len(), 48_000 * 100 / usize::from(percent) / 2 * 2);
        let pitch = f64::from(u32::try_from(teeth(&made)).unwrap_or_default()) / seconds;
        assert!((pitch - 200.0).abs() < 8.0, "{pitch} Hz at {percent} %");
    }
}

#[test]
fn sound_comes_out_while_more_goes_in() {
    let mut stretch = Stretch::new(Tempo::new(150));
    let made = stretch.push(&tone());
    // All but the last moment.
    assert!(made.len() > 48_000 * 100 / 150 - 3000, "{}", made.len());
}

#[test]
fn an_impossible_tempo_is_limited() {
    let tempo = SharedTempo::default();
    assert_eq!(tempo.get(), Tempo::NORMAL);
    tempo.set(0);
    assert_eq!(tempo.get(), Tempo::new(50));
    tempo.set(u16::MAX);
    assert_eq!(tempo.get(), Tempo::new(200));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    #[test]
    fn chunks_of_any_size_give_the_same_sound_of_the_right_length(
        samples in proptest::collection::vec(any::<i16>(), 0..4000),
        percent in 50_u16..=200,
        chunk in 1_usize..3000,
    ) {
        let sound: Vec<u8> = samples.iter().flat_map(|sample| sample.to_le_bytes()).collect();
        let made = stretched(&sound, percent, chunk);
        prop_assert_eq!(made.len(), samples.len() * 100 / usize::from(percent) * 2);
        prop_assert_eq!(made, stretched(&sound, percent, sound.len().max(1)));
    }
}
