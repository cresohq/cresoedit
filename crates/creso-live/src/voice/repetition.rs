//! Recognizes repeated speech before the tempo of the voice changes.

/// Bytes in 20 ms of 24 kHz mono PCM.
const FRAME: usize = 960;
/// Search for a word or a pair like "Punkt null" every 300 to 1100 ms. Shorter
/// words also match in pairs. Four zeros with three separators must fit easily.
const MAX_PERIOD: usize = 55;
const CYCLES: usize = 6;
const HISTORY: usize = MAX_PERIOD * CYCLES;
/// At least 3.2 s, even for a short word.
const MINIMUM: usize = 160;

#[derive(Default)]
pub(super) struct Repetition {
    rest: Vec<u8>,
    levels: Vec<f32>,
    since_check: usize,
}

impl Repetition {
    pub(super) fn push(&mut self, pcm: &[u8]) -> bool {
        self.rest.extend_from_slice(pcm);
        let (frames, tail) = self.rest.as_chunks::<FRAME>();
        let left = tail.len();
        for frame in frames {
            self.levels.push(level(frame));
        }
        self.since_check += frames.len();
        self.rest.drain(..self.rest.len() - left);
        if self.since_check < 5 {
            return false;
        }
        self.since_check = 0;
        self.levels
            .drain(..self.levels.len().saturating_sub(HISTORY));
        self.repeating()
    }

    fn repeating(&self) -> bool {
        for period in 15..=MAX_PERIOD {
            let len = (period * CYCLES).max(MINIMUM);
            let Some(start) = self.levels.len().checked_sub(len) else {
                break;
            };
            let Some(window) = self.levels.get(start..) else {
                break;
            };
            if matches_period(window, period) {
                return true;
            }
        }
        false
    }
}

/// Compare the rise and fall of the voice with itself one period earlier. A
/// second rendering of a word is close in loudness, never sample-identical.
/// Require movement in each cycle: a single pause between two loud stretches
/// would otherwise also be highly correlated with a slightly shifted copy.
fn matches_period(window: &[f32], period: usize) -> bool {
    let mut n = 0.0;
    let mut sum = 0.0;
    let mut squares = 0.0;
    let mut diff = 0.0;
    for (&a, &b) in window.iter().zip(window.iter().skip(period)) {
        n += 2.0;
        sum += a + b;
        squares += b.mul_add(b, a * a);
        diff = (a - b).mul_add(a - b, diff);
    }
    let variation = squares - sum * sum / n;
    // At least 0.76 normalized autocorrelation over the whole run.
    variation > n * 0.5
        && diff < variation * 0.24
        && window.chunks_exact(period).all(|cycle| {
            let high = cycle.iter().copied().fold(f32::MIN, f32::max);
            let low = cycle.iter().copied().fold(f32::MAX, f32::min);
            high - low > 1.0
        })
}

/// Log amplitude, treating background noise as silence.
fn level(frame: &[u8; FRAME]) -> f32 {
    let mut sum = 0.;
    for pair in frame.as_chunks::<2>().0 {
        sum += f32::from(i16::from_le_bytes(*pair)).abs();
    }
    (sum / 480.0).max(80.).log2()
}

#[cfg(test)]
mod tests {
    use super::{FRAME, Repetition};

    fn frames(count: usize, level: i16) -> Vec<u8> {
        level.to_le_bytes().repeat(count * FRAME / 2)
    }

    #[test]
    fn pauses_and_real_repeats_are_not_loops() {
        let zero = [frames(12, 4000), frames(8, 0)].concat();
        let point = [frames(8, 2000), frames(5, 0)].concat();
        let mut address = zero.clone();
        for _ in 0..3 {
            address.extend(&point);
            address.extend(&zero);
        }
        let mut recording = frames(120, 6000);
        recording.extend(frames(105, 0));
        recording.extend(address);
        recording.extend(frames(100, 0));
        recording.extend(zero.repeat(6));
        recording.extend(frames(150, 5000));
        for size in [333, 8192] {
            let mut check = Repetition::default();
            assert!(!recording.chunks(size).any(|chunk| check.push(chunk)));
        }
    }
}
