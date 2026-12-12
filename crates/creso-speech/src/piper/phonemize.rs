//! espeak-ng phonemes for a sentence, in the form Piper voices were trained on.

use std::sync::Mutex;

use super::clauses::Clause;
use super::espeak_data::ensure_espeak_initialized;
use crate::download::SpeechError;

/// espeak-ng keeps global state and is not thread-safe; one phonemization at a time.
static ESPEAK_LOCK: Mutex<()> = Mutex::new(());

/// Phonemizes one sentence with the espeak-ng `voice` (`de`, `en-us`).
pub(crate) fn phonemize_sentence(clauses: &[Clause], voice: &str) -> Result<String, SpeechError> {
    let _guard = ESPEAK_LOCK
        .lock()
        .map_err(|_| SpeechError::Synthesize(String::from("phonemizer lock poisoned")))?;
    ensure_espeak_initialized()?;
    sentence_phonemes(clauses, |text| {
        espeak_rs::text_to_phonemes(text, voice, None)
            .map(|parts| parts.join(" "))
            .map_err(|err| SpeechError::Synthesize(err.to_string()))
    })
}

/// Joins clause phonemes with the punctuation the voice uses for pauses and
/// intonation (piper-phonemize), then decomposes them (NFD) like Piper's training.
///
/// `phonemize` turns one clause (without punctuation) into IPA.
pub(crate) fn sentence_phonemes<F>(
    clauses: &[Clause],
    mut phonemize: F,
) -> Result<String, SpeechError>
where
    F: FnMut(&str) -> Result<String, SpeechError>,
{
    let mut out = String::new();
    for clause in clauses {
        let phonemes = phonemize(&clause.text)?;
        let phonemes = phonemes.split_whitespace().collect::<Vec<_>>().join(" ");
        if phonemes.is_empty() {
            continue;
        }
        out.push_str(&phonemes);
        out.push_str(clause.terminator.phonemes());
    }
    Ok(decompose(out.trim_end()))
}

/// Canonical decomposition for the precomposed letters espeak-ng emits in IPA.
///
/// Piper voices are trained on NFD phonemes: `ç` arrives as `c` + U+0327, and a
/// precomposed `ç` is a token the model never saw.
pub(crate) fn decompose(phonemes: &str) -> String {
    let mut out = String::with_capacity(phonemes.len() + 8);
    for ch in phonemes.chars() {
        match ch {
            'ç' => out.push_str("c\u{327}"),
            'Ç' => out.push_str("C\u{327}"),
            'ã' => out.push_str("a\u{303}"),
            'ẽ' => out.push_str("e\u{303}"),
            'ĩ' => out.push_str("i\u{303}"),
            'õ' => out.push_str("o\u{303}"),
            'ũ' => out.push_str("u\u{303}"),
            'ỹ' => out.push_str("y\u{303}"),
            'ñ' => out.push_str("n\u{303}"),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{decompose, sentence_phonemes};
    use crate::download::SpeechError;
    use crate::piper::clauses::{Clause, Terminator};

    fn clause(text: &str, terminator: Terminator) -> Clause {
        Clause {
            text: text.to_owned(),
            terminator,
        }
    }

    #[test]
    fn clauses_keep_punctuation_and_word_spacing() -> Result<(), SpeechError> {
        let clauses = [
            clause("eins zwei", Terminator::Comma),
            clause("drei", Terminator::Colon),
            clause("vier", Terminator::Question),
        ];
        let phonemes = sentence_phonemes(&clauses, |text| Ok(format!(" {text}  ")))?;
        assert_eq!(phonemes, "eins zwei, drei: vier?");
        let open = [
            clause("a", Terminator::Semicolon),
            clause("b", Terminator::None),
        ];
        assert_eq!(sentence_phonemes(&open, |t| Ok(t.to_owned()))?, "a; b");
        Ok(())
    }

    #[test]
    fn clauses_without_phonemes_are_skipped() -> Result<(), SpeechError> {
        let clauses = [
            clause("x", Terminator::Comma),
            clause("y", Terminator::Period),
        ];
        let phonemes = sentence_phonemes(&clauses, |text| {
            Ok(if text == "x" {
                String::new()
            } else {
                String::from("ʏ")
            })
        })?;
        assert_eq!(phonemes, "ʏ.");
        Ok(())
    }

    #[test]
    fn errors_from_the_phonemizer_propagate() {
        let clauses = [clause("x", Terminator::Period)];
        let result = sentence_phonemes(&clauses, |_| Err(SpeechError::Synthesize("boom".into())));
        assert!(result.is_err());
    }

    #[test]
    fn precomposed_letters_are_decomposed() {
        assert_eq!(decompose("ɪç"), "ɪc\u{327}");
        assert_eq!(decompose("ɑ̃ õ"), "ɑ̃ o\u{303}");
        assert_eq!(decompose("dˈaɪ"), "dˈaɪ");
    }
}
