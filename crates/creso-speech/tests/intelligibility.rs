//! Objective intelligibility check for the read-aloud voices.
//!
//! Synthesizes fixed sentences with each Piper voice, transcribes the audio with a
//! local Whisper model, and compares the words. Needs both voices and the Whisper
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
        "Fertig: Ich habe in erhöht, siehe.",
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
        "Done: I raised in, see.",
    ),
];

#[test]
#[ignore = "needs the installed Piper voices and a Whisper model"]
fn german_voice_is_understood() -> Result<(), Box<dyn Error>> {
    check_voice("de-thorsten-medium", SpeechLanguage::German, GERMAN)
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

    let mut errors = 0_usize;
    let mut words = 0_usize;
    let mut report = String::new();
    for (text, expected) in cases {
        let expected = normalized_words(expected);
        let audio = synthesize_text(voice_id, text)?;
        let pcm = to_whisper_pcm(&audio.samples, audio.sample_rate);
        let heard = creso_speech::transcribe_i16(&judge, &pcm, language)?;
        let distance = word_distance(&expected, &normalized_words(&heard));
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

fn normalized_words(text: &str) -> Vec<String> {
    text.split_whitespace()
        .map(|word| {
            word.chars()
                .filter(|c| c.is_alphanumeric())
                .flat_map(char::to_lowercase)
                .collect::<String>()
        })
        .filter(|word| !word.is_empty())
        .collect()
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
