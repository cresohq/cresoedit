//! Makes speech faster or slower without changing its pitch.
//!
//! The voice program only knows one tempo. This puts short overlapping pieces of its sound
//! closer together or further apart (WSOLA): each piece is taken from near where the tempo wants
//! it, at the place that continues the sound before it best.

use std::sync::Arc;
use std::sync::atomic::{AtomicU16, Ordering};

/// Samples each step makes, 15 ms at 24 kHz. Two neighboring pieces blend over this length.
const STEP: usize = 360;
/// How far from its place a piece may be taken, 10 ms: enough for voices down to 50 Hz.
const REACH: usize = 240;

/// How fast the voice talks, in percent of its own tempo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Tempo(u16);

impl Tempo {
    pub(super) const NORMAL: Self = Self(100);

    /// Slower than half or faster than twice, the sound falls apart.
    pub(super) fn new(percent: u16) -> Self {
        Self(percent.clamp(50, 200))
    }

    pub(super) const fn percent(self) -> u16 {
        self.0
    }

    pub(super) fn factor(self) -> f64 {
        f64::from(self.0) / 100.0
    }

    /// How long `length` of the voice's own sound is at this tempo.
    pub(super) fn length(self, length: usize) -> usize {
        length * 100 / usize::from(self.0)
    }

    /// How much of the voice's own sound becomes `length`.
    fn source(self, length: usize) -> usize {
        length * usize::from(self.0) / 100
    }
}

/// The tempo of everything that is said, which can change at any time.
#[derive(Debug, Clone)]
pub(crate) struct SharedTempo(Arc<AtomicU16>);

impl Default for SharedTempo {
    fn default() -> Self {
        Self(Arc::new(AtomicU16::new(Tempo::NORMAL.0)))
    }
}

impl SharedTempo {
    pub(crate) fn set(&self, percent: u16) {
        self.0.store(percent, Ordering::Relaxed);
    }

    pub(super) fn get(&self) -> Tempo {
        Tempo::new(self.0.load(Ordering::Relaxed))
    }
}

/// Changes the tempo of one sentence: 16-bit little-endian mono PCM in chunks of any size.
#[derive(Debug)]
pub(super) struct Stretch {
    tempo: Tempo,
    /// First byte of a sample that is not complete.
    half: Option<u8>,
    /// Sound that is still needed.
    samples: Vec<i16>,
    /// Samples dropped before `samples`.
    dropped: usize,
    /// Steps made.
    steps: usize,
    /// Where the sound made so far would go on.
    next: usize,
}

impl Stretch {
    pub(super) const fn new(tempo: Tempo) -> Self {
        Self {
            tempo,
            half: None,
            samples: Vec::new(),
            dropped: 0,
            steps: 0,
            next: 0,
        }
    }

    /// Takes more sound and returns what is finished.
    pub(super) fn push(&mut self, sound: &[u8]) -> Vec<u8> {
        if self.tempo == Tempo::NORMAL {
            return sound.to_vec();
        }
        let mut sound = sound;
        if let (Some(low), Some((high, rest))) = (self.half, sound.split_first()) {
            self.samples.push(i16::from_le_bytes([low, *high]));
            self.half = None;
            sound = rest;
        }
        let (whole, rest) = sound.as_chunks::<2>();
        self.samples
            .extend(whole.iter().copied().map(i16::from_le_bytes));
        self.half = rest.first().copied().or(self.half);
        self.make()
    }

    /// Returns the rest once the sentence is complete.
    pub(super) fn finish(mut self) -> Vec<u8> {
        if self.tempo == Tempo::NORMAL {
            return Vec::new();
        }
        let whole = self.tempo.length(self.dropped + self.samples.len());
        let missing = whole.saturating_sub(self.steps * STEP);
        // Silence to blend the last pieces with: the last step starts at most one step late.
        let padded = self.samples.len() + self.tempo.source(STEP) + REACH + 2 * STEP;
        self.samples.resize(padded, 0);
        let mut sound = self.make();
        sound.truncate(missing * 2);
        sound
    }

    fn make(&mut self) -> Vec<u8> {
        let mut made = Vec::new();
        while let Some(start) = self.step(&mut made) {
            self.steps += 1;
            self.next = start + STEP;
            let needed = self.next.min(self.wanted().saturating_sub(REACH));
            let unused = needed.saturating_sub(self.dropped).min(self.samples.len());
            self.samples.drain(..unused);
            self.dropped += unused;
        }
        made
    }

    /// Where the tempo wants the next piece from.
    fn wanted(&self) -> usize {
        self.tempo.source(self.steps * STEP)
    }

    /// One step of sound from the voice's sample `start` on.
    fn piece(&self, start: usize) -> Option<&[i16]> {
        let start = start.checked_sub(self.dropped)?;
        self.samples.get(start..start + STEP)
    }

    /// Makes one step and returns where its piece starts, or `None` until there is more sound.
    fn step(&self, made: &mut Vec<u8>) -> Option<usize> {
        let before = self.piece(self.next)?;
        let wanted = self.wanted();
        self.piece(wanted + REACH)?;
        // Never ahead of the voice: a sentence could end here and would get too long.
        if self.dropped + self.samples.len() <= self.tempo.source((self.steps + 1) * STEP) {
            return None;
        }
        let (mut start, mut piece) = (wanted, self.piece(wanted)?);
        let mut least = difference(before, piece);
        for other in wanted.saturating_sub(REACH)..=wanted + REACH {
            let Some(candidate) = self.piece(other) else {
                continue;
            };
            let differs = difference(before, candidate);
            if differs < least {
                (start, piece, least) = (other, candidate, differs);
            }
        }
        for ((old, new), weight) in before.iter().zip(piece).zip(0_i32..) {
            let steps = i32::try_from(STEP).unwrap_or(i32::MAX);
            let sum = i32::from(*old) * (steps - weight) + i32::from(*new) * weight;
            // Between two samples, so it always fits.
            let sample = i16::try_from(sum / steps).unwrap_or_default();
            made.extend(sample.to_le_bytes());
        }
        Some(start)
    }
}

/// How much two pieces differ.
fn difference(one: &[i16], other: &[i16]) -> u32 {
    one.iter()
        .zip(other)
        .map(|(one, other)| u32::from(one.abs_diff(*other)))
        .sum()
}

#[cfg(test)]
mod tests;
