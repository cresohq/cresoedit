//! Offline Piper neural TTS synthesis to mono f32 PCM.

use std::fs;
use std::path::{Path, PathBuf};

use crate::download::SpeechError;
use crate::tts_download::{tts_json_path, tts_onnx_path};
use crate::tts_models::{TtsModelSpec, tts_model_spec};

/// Maximum characters synthesized in one Piper call (keeps phonemization stable).
const CHUNK_CHARS: usize = 360;
/// Hard cap so a huge agent dump cannot pin the CPU for minutes.
const MAX_SPEAK_CHARS: usize = 6_000;

/// Synthesized mono PCM ready for playback.
#[derive(Debug, Clone)]
pub struct TtsAudio {
    /// Interleaved mono samples in `[-1.0, 1.0]`.
    pub samples: Vec<f32>,
    /// Sample rate in Hz (typically `22_050` for Piper medium voices).
    pub sample_rate: u32,
}

/// Turns plain text into mono PCM using an installed Piper voice.
///
/// # Errors
/// Returns [`SpeechError`] when the voice is missing, unknown, or synthesis fails.
pub fn synthesize_text(model_id: &str, text: &str) -> Result<TtsAudio, SpeechError> {
    let Some(spec) = tts_model_spec(model_id) else {
        return Err(SpeechError::UnknownModel(model_id.to_owned()));
    };
    synthesize_with_spec(spec, text)
}

/// Same as [`synthesize_text`] with an already-resolved catalog entry.
///
/// # Errors
/// Returns [`SpeechError`] when the voice files are missing or Piper fails.
pub fn synthesize_with_spec(spec: &TtsModelSpec, text: &str) -> Result<TtsAudio, SpeechError> {
    let speakable = prepare_speakable_text(text);
    if speakable.is_empty() {
        return Ok(TtsAudio {
            samples: Vec::new(),
            sample_rate: 22_050,
        });
    }

    let onnx = tts_onnx_path(spec);
    let json = tts_json_path(spec);
    if !onnx.is_file() || !json.is_file() {
        return Err(SpeechError::Synthesize(format!(
            "TTS voice `{}` is not installed",
            spec.id
        )));
    }

    // Newer Piper voice JSONs include multi-codepoint diphthong keys (`aɪ`, …) that
    // piper-rs cannot deserialize into `HashMap<char, _>`. Strip those keys into a
    // sidecar config; lookup still works char-by-char for the remaining map.
    let loadable_json = piper_loadable_config_path(&json)?;
    let mut piper = piper_rs::Piper::new(&onnx, &loadable_json)
        .map_err(|err| SpeechError::Synthesize(err.to_string()))?;

    let mut samples = Vec::new();
    let mut sample_rate = 22_050_u32;
    for chunk in chunk_text(&speakable) {
        let (chunk_samples, rate) = piper
            .create(chunk, false, None, None, None, None)
            .map_err(|err| SpeechError::Synthesize(err.to_string()))?;
        sample_rate = rate;
        samples.extend(chunk_samples);
        // Brief pause between chunks so run-on sentences breathe.
        let pad = (rate as usize) / 8;
        samples.extend(std::iter::repeat_n(0.0_f32, pad));
    }

    Ok(TtsAudio {
        samples,
        sample_rate,
    })
}

/// Strips common Markdown noise and caps length for TTS.
#[must_use]
pub fn prepare_speakable_text(text: &str) -> String {
    let without_fences = strip_code_fences(text);
    let mut out = String::with_capacity(without_fences.len());
    let mut prev_space = false;
    for ch in without_fences.chars() {
        let normalized = match ch {
            '`' | '*' | '_' | '#' | '|' | '>' => ' ',
            c if c.is_whitespace() => ' ',
            c => c,
        };
        if normalized == ' ' {
            if prev_space || out.is_empty() {
                continue;
            }
            prev_space = true;
            out.push(' ');
        } else {
            prev_space = false;
            out.push(normalized);
        }
        if out.len() >= MAX_SPEAK_CHARS {
            break;
        }
    }
    out.trim().to_owned()
}

/// Returns a Piper JSON path that `piper-rs` can parse (sidecar if sanitizing needed).
fn piper_loadable_config_path(json_path: &Path) -> Result<PathBuf, SpeechError> {
    let raw = fs::read_to_string(json_path).map_err(SpeechError::Io)?;
    let Some(sanitized) = sanitize_piper_config_json(&raw)? else {
        return Ok(json_path.to_path_buf());
    };
    let sidecar = json_path.with_extension("piper.json");
    if sidecar.is_file() && fs::read_to_string(&sidecar).is_ok_and(|existing| existing == sanitized)
    {
        return Ok(sidecar);
    }
    fs::write(&sidecar, sanitized.as_bytes()).map_err(SpeechError::Io)?;
    Ok(sidecar)
}

/// Drops multi-codepoint `phoneme_id_map` keys. Returns `None` when already loadable.
fn sanitize_piper_config_json(raw: &str) -> Result<Option<String>, SpeechError> {
    let mut value: serde_json::Value = serde_json::from_str(raw)
        .map_err(|err| SpeechError::Synthesize(format!("invalid Piper config JSON: {err}")))?;
    let Some(map) = value
        .get_mut("phoneme_id_map")
        .and_then(|v| v.as_object_mut())
    else {
        return Ok(None);
    };
    let before = map.len();
    map.retain(|key, _| key.chars().count() == 1);
    if map.len() == before {
        return Ok(None);
    }
    serde_json::to_string(&value)
        .map(Some)
        .map_err(|err| SpeechError::Synthesize(format!("failed to rewrite Piper config: {err}")))
}

fn strip_code_fences(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_fence = false;
    for line in text.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

fn chunk_text(text: &str) -> Vec<&str> {
    if text.len() <= CHUNK_CHARS {
        return vec![text];
    }
    let mut chunks = Vec::new();
    let mut start = 0;
    while start < text.len() {
        let hard_end = (start + CHUNK_CHARS).min(text.len());
        let Some(slice) = text.get(start..hard_end) else {
            break;
        };
        let rel_break = slice
            .rfind(['.', '!', '?', '\n', ';', ':'])
            .or_else(|| slice.rfind(' '))
            .filter(|&idx| idx > 0)
            .unwrap_or(slice.len());
        let end = start + rel_break;
        let Some(chunk) = text.get(start..end) else {
            break;
        };
        let trimmed = chunk.trim();
        if !trimmed.is_empty() {
            chunks.push(trimmed);
        }
        start = end;
        while text
            .get(start..start + 1)
            .is_some_and(|c| c.chars().all(char::is_whitespace))
        {
            start += 1;
        }
        if start == end {
            // Avoid infinite loop on pathological input.
            start = hard_end;
        }
    }
    if chunks.is_empty() {
        vec![text]
    } else {
        chunks
    }
}

#[cfg(test)]
mod tests {
    use super::{chunk_text, prepare_speakable_text, sanitize_piper_config_json};

    #[test]
    fn strips_fences_and_markdown_noise() {
        let raw = "Hello **world**\n```rust\nfn main() {}\n```\nDone.";
        let cleaned = prepare_speakable_text(raw);
        assert!(cleaned.contains("Hello world"));
        assert!(cleaned.contains("Done."));
        assert!(!cleaned.contains("fn main"));
        assert!(!cleaned.contains('*'));
    }

    #[test]
    fn chunks_long_text_on_sentence_boundaries() {
        let text = "One. Two. Three. Four. Five. Six. Seven. Eight. Nine. Ten. ";
        let repeated = text.repeat(20);
        let chunks = chunk_text(&repeated);
        assert!(chunks.len() > 1);
        assert!(chunks.iter().all(|c| !c.is_empty()));
    }

    #[test]
    fn sanitizes_multi_codepoint_phoneme_keys() -> Result<(), Box<dyn std::error::Error>> {
        let raw = r#"{"phoneme_id_map":{"a":[1],"aɪ":[2],"b":[3]}}"#;
        let sanitized = sanitize_piper_config_json(raw)?.ok_or("expected rewrite")?;
        let value: serde_json::Value = serde_json::from_str(&sanitized)?;
        let map = value
            .get("phoneme_id_map")
            .and_then(|v| v.as_object())
            .ok_or("map")?;
        assert!(map.contains_key("a"));
        assert!(map.contains_key("b"));
        assert!(!map.contains_key("aɪ"));
        assert!(sanitize_piper_config_json(&sanitized)?.is_none());
        Ok(())
    }
}
