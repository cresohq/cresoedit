//! Understands a spoken yes or no. Everything that is not clearly one of them is no answer.

use crate::phrases::Language;

/// What the user said to a question.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Answer {
    /// A clear yes.
    Yes,
    /// A clear no.
    No,
    /// Anything else.
    Unclear,
}

/// More words than this are an explanation, not an answer.
const MOST_WORDS: usize = 6;

/// Reads `text` as an answer to a yes-or-no question in a call in `language`. Words of other
/// languages do not count, because they can mean something else there.
pub(crate) fn parse_answer(text: &str, language: Language) -> Answer {
    let Some(known) = language.spoken_answers() else {
        return Answer::Unclear;
    };
    let lower = text.to_lowercase().replace('’', "'");
    let words: Vec<&str> = lower
        .split(|ch: char| !(ch.is_alphanumeric() || ch == '\''))
        .filter(|word| !word.is_empty())
        .collect();
    let has = |list: &[&str]| words.iter().any(|word| list.contains(word));
    let all_known = words.iter().all(|word| {
        [known.yes, known.agree, known.no, known.fillers]
            .iter()
            .any(|list| list.contains(word))
    });
    if words.is_empty() || words.len() > MOST_WORDS || !all_known {
        return Answer::Unclear;
    }
    match (has(known.yes), has(known.no)) {
        (false, true) => Answer::No,
        (true, false) => Answer::Yes,
        (false, false) if has(known.agree) => Answer::Yes,
        (true, true) | (false, false) => Answer::Unclear,
    }
}

#[cfg(test)]
mod tests;
