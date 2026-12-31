//! Tracks which sentence of a reply is currently being heard, so playback can resume there.

/// Approximate PCM bytes (24 kHz, 16-bit mono = 48 000 B/s) per spoken-length unit (~15/s),
/// used only while a passage has not finished streaming yet.
const ESTIMATED_BYTES_PER_WEIGHT: u64 = 3_200;

#[derive(Debug, Clone, PartialEq, Eq)]
struct PassageMark {
    start_sentence: usize,
    weights: Vec<usize>,
    byte_start: u64,
    byte_end: Option<u64>,
}

/// Maps played PCM byte offsets back to the sentence being heard.
#[derive(Debug, Default, Clone)]
pub struct PlaybackProgress {
    marks: Vec<PassageMark>,
    received_bytes: u64,
}

impl PlaybackProgress {
    /// Notes that the next incoming sound belongs to a passage starting at `start_sentence`,
    /// whose sentences have relative spoken lengths `weights`.
    pub fn mark(&mut self, start_sentence: usize, weights: &[usize]) {
        if let Some(previous) = self.marks.last_mut() {
            previous.byte_end = Some(self.received_bytes);
        }
        self.marks.push(PassageMark {
            start_sentence,
            weights: weights.to_vec(),
            byte_start: self.received_bytes,
            byte_end: None,
        });
    }

    /// Notes that `bytes` of PCM arrived from the voice.
    pub const fn sound(&mut self, bytes: usize) {
        self.received_bytes = self.received_bytes.saturating_add(bytes as u64);
    }

    /// Notes that the voice finished sending all sound for this reply.
    pub fn finish_stream(&mut self) {
        if let Some(last) = self.marks.last_mut() {
            last.byte_end = Some(self.received_bytes);
        }
    }

    /// Estimates the 0-based sentence index currently heard at `played_bytes`.
    #[must_use]
    pub fn sentence_at(&self, played_bytes: u64) -> Option<usize> {
        let mark = self
            .marks
            .iter()
            .rfind(|mark| mark.byte_start <= played_bytes)
            .or_else(|| self.marks.first())?;
        if mark.weights.len() <= 1 {
            return Some(mark.start_sentence);
        }
        let total_weight: u64 = mark
            .weights
            .iter()
            .map(|&weight| u64::try_from(weight.max(1)).unwrap_or(1))
            .fold(0_u64, u64::saturating_add);
        let total_bytes = mark.byte_end.map_or_else(
            || {
                let estimated = total_weight.saturating_mul(ESTIMATED_BYTES_PER_WEIGHT);
                self.received_bytes
                    .saturating_sub(mark.byte_start)
                    .max(estimated)
            },
            |end| end.saturating_sub(mark.byte_start),
        );
        if total_bytes == 0 || total_weight == 0 {
            return Some(mark.start_sentence);
        }
        let in_passage = played_bytes
            .saturating_sub(mark.byte_start)
            .min(total_bytes);
        let target = (u128::from(in_passage) * u128::from(total_weight)) / u128::from(total_bytes);
        let mut covered = 0_u128;
        for (offset, &weight) in mark.weights.iter().enumerate() {
            covered += u128::from(u64::try_from(weight.max(1)).unwrap_or(1));
            if covered > target {
                return Some(mark.start_sentence + offset);
            }
        }
        Some(mark.start_sentence + mark.weights.len().saturating_sub(1))
    }
}
