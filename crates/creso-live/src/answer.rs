//! Understands a spoken yes or no. Everything that is not clearly one of them is no answer.

/// What the user said to a question.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    /// A clear yes.
    Yes,
    /// A clear no.
    No,
    /// Anything else.
    Unclear,
}

const YES: &[&str] = &[
    "ja", "jo", "jep", "jawohl", "yes", "yeah", "yep", "yup", "sure",
];
/// Agree only without a no next to them: "mach das" but not "mach das nicht".
const AGREE: &[&str] = &[
    "ok",
    "okay",
    "klar",
    "mach",
    "machen",
    "tu",
    "erlaube",
    "erlauben",
    "erlaubt",
    "genehmige",
    "genehmigt",
    "genehmigen",
    "einverstanden",
    "do",
    "allow",
    "approve",
    "approved",
    "go",
];
const NO: &[&str] = &[
    "nein",
    "nee",
    "nö",
    "ne",
    "nicht",
    "no",
    "nope",
    "not",
    "don't",
    "dont",
    "stop",
    "stopp",
    "ablehnen",
    "abgelehnt",
    "deny",
    "denied",
    "reject",
];
/// Say nothing on their own.
const FILLERS: &[&str] = &[
    "bitte", "please", "das", "es", "it", "that", "ruhig", "gerne", "gern", "ahead", "danke",
    "thanks", "lieber", "auf", "keinen", "fall",
];
/// More words than this are an explanation, not an answer.
const MOST_WORDS: usize = 6;

/// Reads `text` as an answer to a yes-or-no question, in German or English.
#[must_use]
pub fn parse_answer(text: &str) -> Answer {
    let lower = text.to_lowercase().replace('’', "'");
    let words: Vec<&str> = lower
        .split(|ch: char| !(ch.is_alphanumeric() || ch == '\''))
        .filter(|word| !word.is_empty())
        .collect();
    let has = |list: &[&str]| words.iter().any(|word| list.contains(word));
    let known = words.iter().all(|word| {
        [YES, AGREE, NO, FILLERS]
            .iter()
            .any(|list| list.contains(word))
    });
    if words.is_empty() || words.len() > MOST_WORDS || !known {
        return Answer::Unclear;
    }
    match (has(YES), has(NO)) {
        (false, true) => Answer::No,
        (true, false) => Answer::Yes,
        (false, false) if has(AGREE) => Answer::Yes,
        (true, true) | (false, false) => Answer::Unclear,
    }
}

#[cfg(test)]
mod tests {
    use super::{Answer, parse_answer};

    #[test]
    fn clear_answers_are_understood() {
        for yes in [
            "Ja",
            "ja, bitte",
            "Yes.",
            "Okay, mach das",
            "Go ahead",
            "Ja, erlauben",
            "do it please",
        ] {
            assert_eq!(parse_answer(yes), Answer::Yes, "{yes}");
        }
        for no in [
            "Nein",
            "nee lieber nicht",
            "Mach das nicht",
            "No, don't",
            "Don’t do it",
            "Stopp",
        ] {
            assert_eq!(parse_answer(no), Answer::No, "{no}");
        }
    }

    #[test]
    fn everything_else_is_no_answer() {
        for unclear in [
            "",
            "ähm",
            "ja nein",
            "bitte",
            "kein Problem",
            "was macht das genau?",
            "ja aber nur wenn die Tests laufen",
            "no problem",
            "ich glaube ja",
            "ja ja ja ja ja ja ja ja",
        ] {
            assert_eq!(parse_answer(unclear), Answer::Unclear, "{unclear}");
        }
    }
}
