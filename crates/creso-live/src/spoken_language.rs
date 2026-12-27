//! Tells German from English in a written reply, because the voice reads better when it knows.

use crate::phrases::Language;

/// Frequent words of only one of the two languages.
const GERMAN: &[&str] = &[
    "der", "das", "und", "ist", "nicht", "ich", "ein", "eine", "einen", "mit", "auf", "für", "den",
    "dem", "zu", "von", "im", "wird", "werden", "sind", "auch", "wenn", "oder", "noch", "kein",
    "keine", "habe", "jetzt", "sich", "wie", "nur", "aber", "beim", "zum", "zur", "du", "wir",
];
const ENGLISH: &[&str] = &[
    "the", "and", "is", "not", "of", "to", "a", "it", "for", "with", "that", "this", "are", "be",
    "have", "has", "you", "i", "we", "from", "by", "as", "or", "but", "if", "when", "your", "can",
    "which", "there", "now", "they", "does",
];

/// The language of `text`, or `None` when it is neither German nor English as far as one can tell.
pub(crate) fn language_of(text: &str) -> Option<Language> {
    let (mut german, mut english) = (0_usize, 0_usize);
    for word in text.split(|ch: char| !ch.is_alphanumeric()) {
        let word = word.to_lowercase();
        if GERMAN.contains(&word.as_str()) {
            german += 1;
        } else if ENGLISH.contains(&word.as_str()) {
            english += 1;
        }
    }
    match german.cmp(&english) {
        std::cmp::Ordering::Greater => Some(Language::German),
        std::cmp::Ordering::Less => Some(Language::English),
        std::cmp::Ordering::Equal => None,
    }
}

#[cfg(test)]
mod tests {
    use super::language_of;
    use crate::phrases::Language;

    #[test]
    fn german_with_english_terms_stays_german() {
        for text in [
            "Der Pull Request ist gemerged und die Tests sind grün.",
            "Ich habe den Branch gepusht, aber das Review fehlt noch.",
        ] {
            assert_eq!(language_of(text), Some(Language::German), "{text}");
        }
    }

    #[test]
    fn english_is_recognized() {
        for text in [
            "The tests pass and the branch is pushed.",
            "I fixed it. You can restart the app now.",
        ] {
            assert_eq!(language_of(text), Some(Language::English), "{text}");
        }
    }

    #[test]
    fn other_text_is_left_to_the_voice() {
        for text in ["", "OK 42", "测试通过了。", "Terminé, tout marche."] {
            assert_eq!(language_of(text), None, "{text}");
        }
    }
}
