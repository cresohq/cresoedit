//! Picks the language Whisper transcribes in when the user lets it detect one.
//!
//! Whisper decides on one language per take and writes everything in it; in a
//! wrong language it translates or garbles the speech. Whisper leans towards
//! English, most of all on short takes full of English technical terms, so a
//! take it hears as English is often German (or another language) with English
//! words. A close call therefore goes to the language the speaker used last
//! (or the system language): generously when Whisper picked English over it,
//! only on a near tie when the preferred language is English itself. A clear
//! detection always wins. Nothing is pinned: any language Whisper knows can
//! still be detected.

/// A detection at or above this probability is trusted outright and
/// remembered as the speaker's recent language.
pub(crate) const CONFIDENT: f32 = 0.8;

/// How many times as likely as the preferred language the detected one may be
/// for the preferred one to win, by the direction of the call.
const OVER_ENGLISH_RATIO: f32 = 3.0;
/// Two languages other than English.
const OTHER_RATIO: f32 = 1.5;
/// Overruling a detected language in favor of English: only near ties.
const TO_ENGLISH_RATIO: f32 = 1.2;

/// The preferred language needs at least this probability to win a close
/// call, so a language Whisper hardly hears is never forced.
const MIN_PREFERRED: f32 = 0.1;

/// The language to transcribe in, and whether the detection was clear enough
/// to remember.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Choice<'a> {
    /// Whisper language code (`de`, `en`, …).
    pub(crate) code: &'a str,
    /// The detected language reached [`CONFIDENT`].
    pub(crate) confident: bool,
}

/// Chooses between Whisper's best guess `detected` and the `preferred`
/// language, given each one's probability.
///
/// Keeps the detection when it is confident, when there is no preferred
/// language, or when the preferred one is far behind; otherwise picks the
/// preferred language.
pub(crate) fn choose<'a>(
    detected: (&'a str, f32),
    preferred: Option<(&'a str, f32)>,
) -> Choice<'a> {
    let (code, probability) = detected;
    let confident = probability >= CONFIDENT;
    let close_call = preferred.filter(|(preferred, preferred_probability)| {
        *preferred != code
            && !confident
            && *preferred_probability >= MIN_PREFERRED
            && probability <= preferred_probability * close_call_ratio(code, preferred)
    });
    Choice {
        code: close_call.map_or(code, |(preferred, _)| preferred),
        confident,
    }
}

/// The ratio up to which `preferred` beats `detected` (see [`OVER_ENGLISH_RATIO`]).
fn close_call_ratio(detected: &str, preferred: &str) -> f32 {
    match (detected, preferred) {
        ("en", _) => OVER_ENGLISH_RATIO,
        (_, "en") => TO_ENGLISH_RATIO,
        _ => OTHER_RATIO,
    }
}

/// The two-letter language of a BCP-47 locale (`de-DE` → `de`), lowercased.
pub(crate) fn primary_subtag(locale: &str) -> Option<String> {
    let primary = locale.split(['-', '_', '.', '@']).next().filter(|tag| {
        (2..=3).contains(&tag.len()) && tag.chars().all(|c| c.is_ascii_alphabetic())
    })?;
    Some(primary.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::{Choice, choose, primary_subtag};

    #[test]
    fn a_confident_detection_wins_and_is_remembered() {
        assert_eq!(
            choose(("en", 0.9), Some(("de", 0.08))),
            Choice {
                code: "en",
                confident: true
            }
        );
    }

    #[test]
    fn a_close_call_goes_to_the_preferred_language() {
        assert_eq!(
            choose(("en", 0.55), Some(("de", 0.4))),
            Choice {
                code: "de",
                confident: false
            }
        );
        // Three times as likely is still close.
        assert_eq!(choose(("en", 0.6), Some(("de", 0.2))).code, "de");
    }

    #[test]
    fn a_preferred_language_far_behind_does_not_win() {
        assert_eq!(choose(("en", 0.7), Some(("de", 0.15))).code, "en");
        assert_eq!(choose(("fr", 0.3), Some(("de", 0.05))).code, "fr");
    }

    #[test]
    fn english_only_wins_a_near_tie_against_another_language() {
        // German detected, the speaker's last take (or the system) was English.
        assert_eq!(choose(("de", 0.7), Some(("en", 0.24))).code, "de");
        assert_eq!(choose(("de", 0.55), Some(("en", 0.4))).code, "de");
        assert_eq!(choose(("de", 0.45), Some(("en", 0.4))).code, "en");
    }

    #[test]
    fn two_other_languages_need_a_close_call() {
        assert_eq!(choose(("fr", 0.5), Some(("de", 0.3))).code, "fr");
        assert_eq!(choose(("fr", 0.45), Some(("de", 0.35))).code, "de");
    }

    #[test]
    fn without_a_preference_the_detection_stands() {
        assert_eq!(
            choose(("es", 0.4), None),
            Choice {
                code: "es",
                confident: false
            }
        );
        assert_eq!(choose(("de", 0.5), Some(("de", 0.5))).code, "de");
    }

    #[test]
    fn reads_the_language_of_a_locale() {
        assert_eq!(primary_subtag("de-DE").as_deref(), Some("de"));
        assert_eq!(primary_subtag("en_US.UTF-8").as_deref(), Some("en"));
        assert_eq!(primary_subtag("FR").as_deref(), Some("fr"));
        assert_eq!(primary_subtag("C"), None);
        assert_eq!(primary_subtag(""), None);
    }
}
