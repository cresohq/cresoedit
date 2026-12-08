//! Turns Whisper segments into the dictated text, dropping silence hallucinations.
//!
//! Whisper tends to emit phrases like "you" or "Thank you." on (near-)silent
//! audio. Each segment carries Whisper's own no-speech probability; when every
//! segment is marked as no-speech, the take held nothing worth inserting.

/// Segments at or above this no-speech probability are treated as silence.
///
/// Silent audio scores above 0.9; real words, even short or quiet ones, score
/// well below this.
const NO_SPEECH_THRESHOLD: f32 = 0.6;

/// One transcribed Whisper segment.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Segment {
    /// Text Whisper produced for the segment.
    pub(crate) text: String,
    /// Whisper's probability that the segment holds no speech.
    pub(crate) no_speech_prob: f32,
}

/// Joins the non-empty segments with single spaces.
///
/// Returns an empty string when every non-empty segment is marked as no-speech.
/// A take with at least one speech segment keeps all of its text.
pub(crate) fn speech_text(segments: &[Segment]) -> String {
    let spoken: Vec<&Segment> = segments
        .iter()
        .filter(|segment| !segment.text.trim().is_empty())
        .collect();
    if spoken
        .iter()
        .all(|segment| segment.no_speech_prob >= NO_SPEECH_THRESHOLD)
    {
        return String::new();
    }
    spoken
        .iter()
        .map(|segment| segment.text.trim())
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests;
