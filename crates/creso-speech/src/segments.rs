//! Turns Whisper segments into the dictated text, dropping hallucinations.
//!
//! Whisper tends to emit phrases like "you" or "Thank you." on (near-)silent
//! audio. Each segment carries Whisper's own no-speech probability; when every
//! segment is marked as no-speech, the take held nothing worth inserting.
//!
//! On real takes Whisper sometimes adds a line it learned from subtitled
//! videos ("Untertitel im Auftrag des ZDF", "Thanks for watching!") or writes
//! its prompt back. Those segments are dropped on their own, and a credit that
//! follows real speech in the same segment is cut off its end.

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
    &["mediagroup", "gmbh", "im", "auftrag", "des", "wdr"],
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

/// Broadcasters whose copyright line Whisper learned from subtitles
/// ("Copyright WDR 2020", "SWR 2021").
const BROADCASTERS: &[&str] = &[
    "ard", "br", "mdr", "ndr", "orf", "rbb", "srf", "swr", "wdr", "zdf",
];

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
/// Otherwise drops only subtitle credits and segments that repeat `prompt`.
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
        .map(|segment| without_trailing_credits(segment.text.trim()))
        .filter(|text| !text.is_empty() && !echoes_prompt(text, prompt))
        .collect::<Vec<_>>()
        .join(" ")
}

/// `text` without the subtitle credits at its end; empty when it is nothing else.
fn without_trailing_credits(mut text: &str) -> &str {
    loop {
        if is_subtitle_credit(text) {
            return "";
        }
        let Some((speech, sentence)) = split_last_sentence(text) else {
            return text;
        };
        if !is_subtitle_credit(sentence) {
            return text;
        }
        text = speech;
    }
}

/// Splits `text` before its last sentence, or `None` when it is a single one.
fn split_last_sentence(text: &str) -> Option<(&str, &str)> {
    text.rmatch_indices(char::is_whitespace)
        .map(|(at, _)| text.split_at(at))
        .find(|(before, _)| before.ends_with(['.', '!', '?', '…']))
        .map(|(before, sentence)| (before, sentence.trim_start()))
}

/// Whether `text` is a broadcaster's copyright line or one of the
/// [`SUBTITLE_CREDITS`] with at most [`CREDIT_EXTRA_WORDS`] around it.
fn is_subtitle_credit(text: &str) -> bool {
    let words = words(text);
    if is_broadcaster_copyright(&words) {
        return true;
    }
    SUBTITLE_CREDITS.iter().any(|credit| {
        words.len() <= credit.len() + CREDIT_EXTRA_WORDS
            && words
                .windows(credit.len())
                .any(|window| window.iter().zip(credit.iter()).all(|(a, b)| a == b))
    })
}

/// Whether `words` are only a broadcaster with "copyright", a year, or both.
/// Any other word makes it a sentence someone may have dictated.
fn is_broadcaster_copyright(words: &[String]) -> bool {
    let is_broadcaster = |word: &String| BROADCASTERS.contains(&word.as_str());
    let is_mark = |word: &String| word == "copyright" || is_year(word);
    words.iter().any(is_broadcaster)
        && words.iter().any(is_mark)
        && words
            .iter()
            .all(|word| is_broadcaster(word) || is_mark(word))
}

/// Whether `word` is a year from 1900 to 2099.
fn is_year(word: &str) -> bool {
    word.len() == 4 && word.parse().is_ok_and(|year| (1900..2100).contains(&year))
}

#[cfg(test)]
mod tests;
