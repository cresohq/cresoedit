//! The initial prompt that tells Whisper which words to expect.
//!
//! Whisper spells a word it saw in the prompt far more reliably, which matters
//! for dictating about code: tool names, product names, and English terms in
//! German sentences. The prompt does not change the detected language.

/// Terms people say when dictating to a coding agent, in their usual spelling.
const BUILT_IN_TERMS: &[&str] = &[
    "CresoEdit",
    "Rust",
    "Cargo",
    "Clippy",
    "Git",
    "GitHub",
    "Commit",
    "Branch",
    "Merge",
    "Rebase",
    "Pull Request",
    "Issue",
    "README",
    "JSON",
    "TOML",
    "API",
    "CLI",
    "TypeScript",
    "Claude",
    "Codex",
];

/// Whisper uses at most half its 448-token text context for the prompt
/// (224 tokens) and drops the rest; this keeps the prompt well inside it
/// (about four characters per token).
const MAX_PROMPT_CHARS: usize = 600;

/// Spans of at least this many prompt terms count as Whisper writing its
/// prompt back; a single dictated term ("Language Server Protocol") does not.
const MIN_ECHOED_TERMS: usize = 3;

/// The comma-separated prompt: the user's own `vocabulary` first, then the
/// built-in terms, without repeats (case-insensitive) or control characters,
/// and cut at whole terms to [`MAX_PROMPT_CHARS`].
pub(crate) fn initial_prompt<S: AsRef<str>>(vocabulary: &[S]) -> String {
    let mut terms: Vec<String> = Vec::new();
    let candidates = vocabulary
        .iter()
        .map(AsRef::as_ref)
        .chain(BUILT_IN_TERMS.iter().copied())
        // whisper.cpp takes the prompt as a C string: a NUL would end it.
        .map(|term| term.replace(char::is_control, " ").trim().to_owned());
    let mut length = 0;
    for term in candidates {
        if term.is_empty() || terms.iter().any(|known| known.eq_ignore_ascii_case(&term)) {
            continue;
        }
        let added = term.len() + if terms.is_empty() { 0 } else { 2 };
        if length + added > MAX_PROMPT_CHARS {
            break;
        }
        length += added;
        terms.push(term);
    }
    terms.join(", ")
}

/// Lowercase words of `text` without punctuation, for comparing a segment
/// with the prompt.
pub(crate) fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// Whether `segment` only repeats the prompt: [`MIN_ECHOED_TERMS`] or more
/// whole consecutive terms of it, in order. Whisper sometimes writes its
/// prompt back on quiet audio instead of transcribing it.
pub(crate) fn echoes_prompt(segment: &str, prompt: &str) -> bool {
    let segment = words(segment);
    if segment.is_empty() {
        return false;
    }
    let terms: Vec<Vec<String>> = prompt.split(',').map(words).collect();
    (0..terms.len()).any(|start| {
        let mut span: Vec<&String> = Vec::new();
        for (count, term) in terms.iter().skip(start).enumerate() {
            span.extend(term);
            if span.len() >= segment.len() {
                return count + 1 >= MIN_ECHOED_TERMS
                    && span.len() == segment.len()
                    && span.iter().zip(&segment).all(|(a, b)| *a == b);
            }
        }
        false
    })
}

#[cfg(test)]
mod tests {
    use super::{MAX_PROMPT_CHARS, echoes_prompt, initial_prompt};

    #[test]
    fn puts_the_users_terms_first_without_repeats() {
        let prompt = initial_prompt(&["  Tauri ", "rust", "", "Hyprland"]);
        assert!(prompt.starts_with("Tauri, rust, Hyprland, CresoEdit, Cargo"));
        assert!(!prompt.contains("Rust,"));
    }

    #[test]
    fn stays_within_the_prompt_budget_at_whole_terms() {
        let long: Vec<String> = (0..200).map(|i| format!("Term{i}")).collect();
        let prompt = initial_prompt(&long);
        assert!(prompt.len() <= MAX_PROMPT_CHARS);
        assert!(prompt.ends_with(|c: char| c.is_ascii_digit()));
        assert!(prompt.starts_with("Term0, Term1"));
    }

    #[test]
    fn without_vocabulary_the_built_in_terms_remain() {
        let prompt = initial_prompt::<&str>(&[]);
        assert!(prompt.starts_with("CresoEdit, Rust"));
        assert!(prompt.contains("Pull Request"));
    }

    #[test]
    fn recognizes_a_segment_that_repeats_the_prompt() {
        let prompt = "CresoEdit, Rust, Cargo, Clippy, Git";
        assert!(echoes_prompt("Rust, Cargo, Clippy.", prompt));
        assert!(!echoes_prompt("Rust Cargo", prompt));
        assert!(!echoes_prompt("Mach mal cargo clippy", prompt));
        assert!(!echoes_prompt("Clippy, Cargo, Rust", prompt));
    }

    #[test]
    fn a_dictated_vocabulary_term_is_not_an_echo() {
        let prompt = initial_prompt(&["Language Server Protocol"]);
        assert!(!echoes_prompt("Language Server Protocol.", &prompt));
        assert!(!echoes_prompt("Pull Request", &prompt));
        assert!(echoes_prompt(
            "Language Server Protocol, CresoEdit, Rust",
            &prompt
        ));
    }

    #[test]
    fn control_characters_never_reach_the_prompt() {
        let prompt = initial_prompt(&["Ta\0uri", "\n"]);
        assert!(prompt.starts_with("Ta uri, CresoEdit"));
        assert!(!prompt.contains(char::is_control));
    }
}
