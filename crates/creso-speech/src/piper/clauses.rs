//! Splits speakable text into sentences and clauses the way Piper phonemizes it.
//!
//! Piper voices are trained on espeak-ng phonemes with the clause punctuation
//! (`, . ? ! : ;`) kept as tokens; that punctuation is what makes the voice pause
//! and change intonation. Each sentence is synthesized on its own.

/// Punctuation that ended a clause, as the voice expects it after the phonemes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Terminator {
    Period,
    Question,
    Exclamation,
    Comma,
    Colon,
    Semicolon,
    /// Clause cut without punctuation (end of text or an over-long clause).
    None,
}

impl Terminator {
    /// Phoneme-string suffix, matching piper-phonemize.
    pub(crate) const fn phonemes(self) -> &'static str {
        match self {
            Self::Period => ".",
            Self::Question => "?",
            Self::Exclamation => "!",
            Self::Comma => ", ",
            Self::Colon => ": ",
            Self::Semicolon => "; ",
            Self::None => " ",
        }
    }

    const fn ends_sentence(self) -> bool {
        matches!(self, Self::Period | Self::Question | Self::Exclamation)
    }

    const fn from_char(c: char) -> Option<Self> {
        match c {
            '.' => Some(Self::Period),
            '?' => Some(Self::Question),
            '!' => Some(Self::Exclamation),
            ',' => Some(Self::Comma),
            ':' => Some(Self::Colon),
            ';' => Some(Self::Semicolon),
            _ => None,
        }
    }
}

/// One clause: the words without their punctuation, and the punctuation itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Clause {
    pub text: String,
    pub terminator: Terminator,
}

/// Longest clause handed to espeak in one piece.
const MAX_CLAUSE_CHARS: usize = 240;
/// Longest sentence synthesized in one model run.
const MAX_SENTENCE_CHARS: usize = 480;
/// Short words whose trailing `.` abbreviates rather than ends a sentence.
const ABBREVIATIONS: &[&str] = &[
    "bzw", "ca", "dr", "etc", "evtl", "ggf", "inkl", "mr", "mrs", "ms", "nr", "prof", "usw", "vgl",
    "vs",
];

/// Splits `text` into sentences, each a list of clauses.
pub(crate) fn split_sentences(text: &str) -> Vec<Vec<Clause>> {
    let mut sentences = Vec::new();
    let mut sentence: Vec<Clause> = Vec::new();
    let mut sentence_chars = 0;
    for clause in split_clauses(text) {
        let ends = clause.terminator.ends_sentence();
        sentence_chars += clause.text.chars().count();
        sentence.push(clause);
        if ends || sentence_chars >= MAX_SENTENCE_CHARS {
            sentences.push(std::mem::take(&mut sentence));
            sentence_chars = 0;
        }
    }
    if !sentence.is_empty() {
        sentences.push(sentence);
    }
    sentences
}

fn split_clauses(text: &str) -> Vec<Clause> {
    let chars: Vec<char> = text.chars().collect();
    let mut clauses = Vec::new();
    let mut current = String::new();
    let mut i = 0;
    while let Some(&ch) = chars.get(i) {
        let next = chars.get(i + 1).copied();
        let at_break = next.is_none_or(char::is_whitespace);
        if let Some(terminator) = Terminator::from_char(ch).filter(|_| at_break)
            && !(ch == '.' && is_abbreviation(&current))
        {
            // `?!`, `...`: the run before the space counts once, as its strongest mark.
            let terminator = strongest_in_run(&chars, i, terminator);
            push_clause(&mut clauses, &mut current, terminator);
            i += 1;
            continue;
        }
        current.push(ch);
        if current.chars().count() >= MAX_CLAUSE_CHARS && ch.is_whitespace() {
            push_clause(&mut clauses, &mut current, Terminator::None);
        }
        i += 1;
    }
    push_clause(&mut clauses, &mut current, Terminator::None);
    clauses
}

/// Walks back over a punctuation run ending at `end` (`?!`, `!!`, `...`).
fn strongest_in_run(chars: &[char], end: usize, last: Terminator) -> Terminator {
    let mut strongest = last;
    let mut j = end;
    while j > 0 {
        j -= 1;
        match chars.get(j).copied().and_then(Terminator::from_char) {
            Some(Terminator::Question) => strongest = Terminator::Question,
            Some(Terminator::Exclamation) if strongest != Terminator::Question => {
                strongest = Terminator::Exclamation;
            }
            Some(_) => {}
            None => break,
        }
    }
    strongest
}

fn push_clause(clauses: &mut Vec<Clause>, current: &mut String, terminator: Terminator) {
    // Strip a punctuation run in front of the final mark (`?!` → text before `?`).
    let text = current
        .trim()
        .trim_end_matches(['.', ',', ';', ':', '!', '?'])
        .trim();
    if text.chars().any(char::is_alphanumeric) {
        clauses.push(Clause {
            text: text.to_owned(),
            terminator,
        });
    } else if let Some(last) = clauses.last_mut()
        && terminator.ends_sentence()
    {
        // A bare mark after a clause (`word …?`) still ends the sentence.
        last.terminator = terminator;
    }
    current.clear();
}

/// `z.B.`, `e.g.`, `Nr.`, single letters: a `.` that does not end the sentence.
fn is_abbreviation(before: &str) -> bool {
    let Some(word) = before.split_whitespace().last() else {
        return false;
    };
    let last_part = word.rsplit('.').next().unwrap_or(word);
    last_part.chars().count() == 1 && last_part.chars().all(char::is_alphabetic)
        || ABBREVIATIONS.contains(&word.to_lowercase().as_str())
}

#[cfg(test)]
mod tests;
