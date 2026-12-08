//! Objective intelligibility check for the read-aloud voices.
//!
//! Synthesizes fixed sentences with each Piper voice, transcribes the audio with a
//! local Whisper model, and compares the words. Needs the voices and the Whisper
//! model installed (Settings → Speech), so it only runs on request:
//!
//! ```sh
//! cargo test --release -p creso-speech --test intelligibility -- --ignored --nocapture
//! ```
//!
//! `CRESO_TTS_JUDGE=base-q5_1` picks a weaker (stricter) Whisper model as the judge.

use std::error::Error;
use std::fmt::Write as _;
use std::io::Write as _;

use creso_speech::{
    SpeechLanguage, model_installed, model_path, model_spec, synthesize_text, tts_model_installed,
};

/// Default Whisper judge: the most accurate model the app offers.
const DEFAULT_JUDGE_MODEL_ID: &str = "small-q5_1";
/// Whisper wants 16 kHz mono.
const WHISPER_RATE: u32 = 16_000;
/// Highest word error rate a voice may reach over all its sentences.
const MAX_WORD_ERROR_RATE: f64 = 0.10;

/// `(text sent to the voice, words a listener should hear)`.
const GERMAN: &[(&str, &str)] = &[
    (
        "Ich habe die Datei gespeichert, und alle Tests laufen jetzt wieder.",
        "Ich habe die Datei gespeichert, und alle Tests laufen jetzt wieder.",
    ),
    (
        "Heute scheint die Sonne, aber morgen soll es regnen.",
        "Heute scheint die Sonne, aber morgen soll es regnen.",
    ),
    (
        "Kannst du mir bitte sagen, wie spät es ist?",
        "Kannst du mir bitte sagen, wie spät es ist?",
    ),
    (
        "Die neue Version ist schneller und braucht weniger Speicher.",
        "Die neue Version ist schneller und braucht weniger Speicher.",
    ),
    (
        "Mein Nachbar hat einen kleinen Hund, der jeden Morgen bellt.",
        "Mein Nachbar hat einen kleinen Hund, der jeden Morgen bellt.",
    ),
    (
        "**Fertig:** Ich habe `max_speak_chars` in `src/synthesize.rs` erhöht ✅, siehe https://example.com/docs.",
        "Fertig: Ich habe in synthesize Punkt RS erhöht, siehe.",
    ),
    (
        "Ich habe `Cargo.toml` geändert und den Port auf `8080` gesetzt.",
        "Ich habe Cargo Punkt toml geändert und den Port auf 8080 gesetzt.",
    ),
];

const ENGLISH: &[(&str, &str)] = &[
    (
        "I saved the file, and all the tests pass again.",
        "I saved the file, and all the tests pass again.",
    ),
    (
        "The weather is nice today, but it will rain tomorrow.",
        "The weather is nice today, but it will rain tomorrow.",
    ),
    (
        "Can you tell me what time it is?",
        "Can you tell me what time it is?",
    ),
    (
        "The new version is faster and uses less memory.",
        "The new version is faster and uses less memory.",
    ),
    (
        "My neighbor has a small dog that barks every morning.",
        "My neighbor has a small dog that barks every morning.",
    ),
    (
        "**Done:** I raised `max_speak_chars` in `src/synthesize.rs` ✅, see https://example.com/docs.",
        "Done: I raised in synthesize dot RS, see.",
    ),
    (
        "I changed `Cargo.toml` and set the port to `8080`.",
        "I changed Cargo dot toml and set the port to 8080.",
    ),
];

#[test]
#[ignore = "needs the installed Piper voices and a Whisper model"]
fn german_voice_is_understood() -> Result<(), Box<dyn Error>> {
    check_voice("de-thorsten-medium", SpeechLanguage::German, GERMAN)
}

#[test]
#[ignore = "needs the installed Piper voices and a Whisper model"]
fn german_female_voice_is_understood() -> Result<(), Box<dyn Error>> {
    check_voice("de-kerstin-medium", SpeechLanguage::German, GERMAN)
}

#[test]
#[ignore = "needs the installed Piper voices and a Whisper model"]
fn english_voice_is_understood() -> Result<(), Box<dyn Error>> {
    check_voice("en-lessac-medium", SpeechLanguage::English, ENGLISH)
}

fn check_voice(
    voice_id: &str,
    language: SpeechLanguage,
    cases: &[(&str, &str)],
) -> Result<(), Box<dyn Error>> {
    let judge_id =
        std::env::var("CRESO_TTS_JUDGE").unwrap_or_else(|_| DEFAULT_JUDGE_MODEL_ID.to_owned());
    if !tts_model_installed(voice_id) {
        return Err(format!("voice `{voice_id}` is not installed").into());
    }
    if !model_installed(&judge_id) {
        return Err(format!("Whisper model `{judge_id}` is not installed").into());
    }
    let judge = model_path(model_spec(&judge_id).ok_or("unknown Whisper model")?);

    let dot = match language {
        SpeechLanguage::German => "punkt",
        _ => "dot",
    };
    let mut errors = 0_usize;
    let mut words = 0_usize;
    let mut report = String::new();
    for (text, expected) in cases {
        let expected = normalized_words(expected, dot);
        let audio = synthesize_text(voice_id, text)?;
        let pcm = to_whisper_pcm(&audio.samples, audio.sample_rate);
        let heard = creso_speech::transcribe_i16(&judge, &pcm, language)?;
        let distance = word_distance(&expected, &normalized_words(&heard, dot));
        errors += distance;
        words += expected.len();
        writeln!(
            report,
            "  [{distance} wrong] {text}\n      heard: {}",
            heard.trim()
        )?;
    }
    #[expect(clippy::cast_precision_loss, reason = "word counts are tiny")]
    let rate = errors as f64 / words.max(1) as f64;
    let summary = format!(
        "{voice_id} (judge {judge_id}): word error rate {:.1}% ({errors}/{words})\n{report}",
        rate * 100.0
    );
    // Report even on success so a run documents the before/after numbers.
    writeln!(std::io::stderr().lock(), "{summary}")?;
    if rate > MAX_WORD_ERROR_RATE {
        return Err(summary.into());
    }
    Ok(())
}

/// Linear resampling to 16 kHz, clipped to the range the speakers can play.
fn to_whisper_pcm(samples: &[f32], rate: u32) -> Vec<i16> {
    if rate == 0 || samples.is_empty() {
        return Vec::new();
    }
    let step = f64::from(rate) / f64::from(WHISPER_RATE);
    let mut out = Vec::new();
    let mut position = 0.0_f64;
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "sample positions are small and non-negative"
    )]
    while (position as usize) + 1 < samples.len() {
        let index = position as usize;
        let frac = (position - index as f64) as f32;
        let a = samples.get(index).copied().unwrap_or(0.0);
        let b = samples.get(index + 1).copied().unwrap_or(a);
        let value = (b - a).mul_add(frac, a).clamp(-1.0, 1.0);
        out.push((value * 32_767.0) as i16);
        position += step;
    }
    out
}

/// Lowercase words without punctuation, written the same way whether Whisper
/// heard `synthesize.rs` or `synthesize dot R S`, and `8.080` or `8080`.
fn normalized_words(text: &str, dot: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    let mut spelling = false;
    for word in text.split_whitespace() {
        // A dot inside a word is a spoken file-name dot; between digits it groups thousands.
        let parts: Vec<&str> = word.trim_matches('.').split('.').collect();
        let is_number = parts
            .iter()
            .all(|part| part.chars().all(|c| c.is_ascii_digit() || c == ','));
        let parts = if is_number { vec![word] } else { parts };
        for (index, part) in parts.iter().enumerate() {
            if index > 0 {
                words.push(dot.to_owned());
                spelling = false;
            }
            let cleaned: String = part
                .chars()
                .filter(|c| c.is_alphanumeric())
                .flat_map(char::to_lowercase)
                .collect();
            if cleaned.is_empty() {
                continue;
            }
            // Spelled letters (`R S`) count as one word (`rs`).
            let is_letter = cleaned.chars().count() == 1;
            if is_letter
                && spelling
                && let Some(last) = words.last_mut()
            {
                last.push_str(&cleaned);
                continue;
            }
            spelling = is_letter;
            words.push(cleaned);
        }
    }
    words
}

/// Levenshtein distance over words (substitutions, insertions, deletions).
fn word_distance(expected: &[String], got: &[String]) -> usize {
    let mut previous: Vec<usize> = (0..=got.len()).collect();
    for (i, want) in expected.iter().enumerate() {
        let mut current = vec![i + 1];
        for (j, have) in got.iter().enumerate() {
            let substitute = previous.get(j).copied().unwrap_or(0) + usize::from(want != have);
            let delete = previous.get(j + 1).copied().unwrap_or(0) + 1;
            let insert = current.get(j).copied().unwrap_or(0) + 1;
            current.push(substitute.min(delete).min(insert));
        }
        previous = current;
    }
    previous.last().copied().unwrap_or(0)
}
