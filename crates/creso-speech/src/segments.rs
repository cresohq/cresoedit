//! Turns Whisper segments into the dictated text, dropping hallucinations.
//!
//! Whisper tends to emit phrases like "you" or "Thank you." on (near-)silent
//! audio. Each segment carries Whisper's own no-speech probability; when every
//! segment is marked as no-speech, the take held nothing worth inserting.
//!
//! On real takes Whisper sometimes adds a line it learned from subtitled
//! videos ("Untertitel im Auftrag des ZDF", "Thanks for watching!") or writes
//! its prompt back. Those segments are dropped on their own.

use crate::prompt::{echoes_prompt, words};

/// Segments at or above this no-speech probability are treated as silence.
///
/// Silent audio scores above 0.9; real words, even short or quiet ones, score
/// well below this.
const NO_SPEECH_THRESHOLD: f32 = 0.6;

/// Word runs from Whisper's subtitle hallucinations. A segment that is little
/// more than one of them (see [`CREDIT_EXTRA_WORDS`]) is dropped.
const SUBTITLE_CREDITS: &[&[&str]] = &[
    &["im", "auftrag", "des", "zdf"],
    &["untertitelung", "des", "zdf"],
    &["untertitel", "im", "auftrag"],
    &["amara", "org"],
    &["stephanie", "geiges"],
    &["fürs", "zuschauen"],
    &["thanks", "for", "watching"],
    &["thank", "you", "for", "watching"],
    &["sous", "titrage"],
    &["a", "cura", "di", "qtss"],
];

/// Words a credit segment may have beyond the credit itself ("…, 2021",
/// "Untertitel der …-Community"). A longer segment is a real sentence that
/// mentions the phrase.
const CREDIT_EXTRA_WORDS: usize = 3;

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
/// Otherwise drops only segments that are subtitle credits or repeat `prompt`.
pub(crate) fn speech_text(segments: &[Segment], prompt: &str) -> String {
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
        .filter(|text| !is_subtitle_credit(text) && !echoes_prompt(text, prompt))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Whether `text` is one of the [`SUBTITLE_CREDITS`] with at most
/// [`CREDIT_EXTRA_WORDS`] around it.
fn is_subtitle_credit(text: &str) -> bool {
    let words = words(text);
    SUBTITLE_CREDITS.iter().any(|credit| {
        words.len() <= credit.len() + CREDIT_EXTRA_WORDS
            && words
                .windows(credit.len())
                .any(|window| window.iter().zip(credit.iter()).all(|(a, b)| a == b))
    })
}

#[cfg(test)]
mod tests;
