//! Code-like terms a voice can still say: file names, path ends, versions, and
//! short inline code (`42`, `gpt-5`, `200 ms`).
//!
//! espeak-ng (which phonemizes for Piper) swallows the dot in `Cargo.toml` in
//! German and reads `json` or `README` with German rules, so file names are
//! written out word by word for the voice's language.
//!
//! The Remote Companion runs a JavaScript port of these rules
//! (`crates/creso-remote/web/speakable_terms.js`); change both together.

use super::inline::is_identifier;
use crate::tts_models::VoiceLanguage;

/// Longest inline code span that is still read as a term (longer spans are code).
const MAX_CODE_TERM_CHARS: usize = 24;
/// Longest file name or path segment a voice is asked to read.
const MAX_FILE_NAME_CHARS: usize = 40;
/// Longest unit after a number in inline code (`ms`, `KB`, `GiB`).
const MAX_UNIT_CHARS: usize = 3;

/// Words espeak-ng reads wrong in a language, and what the voice gets instead.
/// Keys are lowercase; lookups ignore case.
const GERMAN_PRONUNCIATIONS: &[(&str, &str)] = &[
    ("json", "Dschejsen"),
    ("license", "Leisens"),
    ("readme", "Riedmi"),
    ("utf", "U T F"),
];

/// The text kept for an inline code span, or `None` when the span is code to
/// leave out.
///
/// Kept: paths and file names (`src/main.rs`), one short term of letters,
/// digits, dots, and hyphens (`cargo`, `42`, `v1.2.0`, `gpt-5`, `#141`), and a
/// number with a unit (`200 ms`). Left out: calls, `snake_case`, `camelCase`
/// with two or more humps, flags, and anything longer.
pub(super) fn code_span_text(content: &str) -> Option<&str> {
    let content = content.trim();
    let mut words = content.split_whitespace();
    let first = words.next()?;
    match (words.next(), words.next()) {
        (None, _) => (is_path(first) || is_short_term(first)).then_some(content),
        (Some(unit), None) => (is_number(first) && is_unit(unit)).then_some(content),
        _ => None,
    }
}

fn is_short_term(term: &str) -> bool {
    // `#141`, `-1`, `1_000`: numbers are always read.
    if let Some(number) = term.strip_prefix(['#', '-']) {
        return is_number(number) || digit_groups(number).is_some();
    }
    if digit_groups(term).is_some() {
        return true;
    }
    term.chars().count() <= MAX_CODE_TERM_CHARS
        && term.chars().next().is_some_and(char::is_alphanumeric)
        && term.chars().last().is_some_and(char::is_alphanumeric)
        && term
            .chars()
            .all(|c| c.is_alphanumeric() || c == '.' || c == '-')
        && !is_identifier(term)
}

/// `1_000_000` → `1000000` (digit groups as Rust and Python write numbers).
pub(super) fn digit_groups(core: &str) -> Option<String> {
    let is_grouped = core.contains('_')
        && core
            .split('_')
            .all(|group| !group.is_empty() && group.chars().all(|c| c.is_ascii_digit()));
    is_grouped.then(|| core.replace('_', ""))
}

fn is_number(word: &str) -> bool {
    word.chars().next().is_some_and(|c| c.is_ascii_digit())
        && word.chars().last().is_some_and(|c| c.is_ascii_digit())
        && word
            .chars()
            .all(|c| c.is_ascii_digit() || c == '.' || c == ',')
}

fn is_unit(word: &str) -> bool {
    word == "%"
        || (1..=MAX_UNIT_CHARS).contains(&word.chars().count())
            && word.chars().all(char::is_alphabetic)
}

/// File paths (`src/main.rs`, `~/.config`, `C:\x`) and file names (`Cargo.toml`).
pub(super) fn is_path(core: &str) -> bool {
    let separators = core.chars().filter(|&c| c == '/' || c == '\\').count();
    if separators > 0 {
        if core.starts_with(['/', '~', '.', '\\']) || separators >= 2 {
            return true;
        }
        // `and/or`, `24/7`, `km/h` are words and numbers, `src/main.rs` is a path.
        return core
            .split(['/', '\\'])
            .any(|segment| segment.contains(['.', '_']));
    }
    has_file_extension(core) || is_dotfile(core)
}

/// Hidden files and folders: `.env`, `.gitignore`, `.config`.
fn is_dotfile(core: &str) -> bool {
    core.strip_prefix('.').is_some_and(|name| {
        name.chars().count() >= 2
            && name.chars().next().is_some_and(char::is_alphabetic)
            && name
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '_'))
    })
}

/// `name.ext` with a short lowercase extension; `z.B.`, `e.g.`, and `2.3` are not file names.
fn has_file_extension(core: &str) -> bool {
    let Some((name, ext)) = core.rsplit_once('.') else {
        return false;
    };
    let ext_len = ext.chars().count();
    (1..=5).contains(&ext_len)
        && ext
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && ext.chars().any(|c| c.is_ascii_lowercase())
        && name.chars().count() >= 2
        && name.chars().any(char::is_alphabetic)
}

/// Speaks a path as its last segment (`crates/x/src/lib.rs` → `lib dot R S`,
/// `/usr/local/bin` → `bin`); `None` when nothing speakable is left (`~/`, `C:\`).
pub(super) fn speak_path(core: &str, language: VoiceLanguage) -> Option<String> {
    let segment = core.rsplit(['/', '\\']).find(|s| !s.is_empty())?;
    if matches!(segment, "~" | "." | "..")
        || segment.contains(':')
        || segment.chars().count() > MAX_FILE_NAME_CHARS
    {
        return None;
    }
    speak_file_name(segment, language)
}

/// `Cargo.toml` → `Cargo dot toml` / `Cargo Punkt toml`, `.env` → `dot env`.
fn speak_file_name(name: &str, language: VoiceLanguage) -> Option<String> {
    let dot = match language {
        VoiceLanguage::German => "Punkt",
        VoiceLanguage::English => "dot",
    };
    let parts: Vec<&str> = name.split('.').collect();
    let last = parts.len().saturating_sub(1);
    let mut words: Vec<String> = Vec::new();
    let mut has_name = false;
    for (index, part) in parts.iter().enumerate() {
        if index > 0 {
            words.push(dot.to_owned());
        }
        let spoken = if index == last && index > 0 {
            speak_extension(part, language)
        } else {
            speak_stem(part, language)
        };
        if !spoken.is_empty() {
            has_name = true;
            words.push(spoken);
        }
    }
    has_name.then(|| words.join(" "))
}

/// File name before the extension: `_` becomes a pause, other symbols go.
fn speak_stem(stem: &str, language: VoiceLanguage) -> String {
    let words: String = stem
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' {
                c
            } else {
                ' '
            }
        })
        .collect();
    words
        .split_whitespace()
        .map(|word| pronounce(word, language))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Extensions without a vowel or of two letters are spelled (`rs` → `R S`,
/// `html` → `H T M L`); others are read as a word (`toml`, `lock`).
fn speak_extension(ext: &str, language: VoiceLanguage) -> String {
    if let Some(spoken) = pronunciation(ext, language) {
        return spoken.to_owned();
    }
    let has_vowel = ext
        .chars()
        .any(|c| matches!(c.to_ascii_lowercase(), 'a' | 'e' | 'i' | 'o' | 'u' | 'y'));
    if ext.chars().count() <= 2 || !has_vowel {
        return ext
            .chars()
            .map(|c| c.to_ascii_uppercase().to_string())
            .collect::<Vec<_>>()
            .join(" ");
    }
    ext.to_owned()
}

/// Replaces a word (or each part of a hyphenated word) that espeak-ng reads
/// wrong in `language`: `JSON` → `Dschejsen`, `UTF-8` → `U T F 8` in German.
pub(super) fn pronounce(word: &str, language: VoiceLanguage) -> String {
    if let Some(spoken) = pronunciation(word, language) {
        return spoken.to_owned();
    }
    if !word.contains('-')
        || !word
            .split('-')
            .any(|p| pronunciation(p, language).is_some())
    {
        return word.to_owned();
    }
    word.split('-')
        .filter(|part| !part.is_empty())
        .map(|part| pronunciation(part, language).unwrap_or(part))
        .collect::<Vec<_>>()
        .join(" ")
}

fn pronunciation(word: &str, language: VoiceLanguage) -> Option<&'static str> {
    let table = match language {
        VoiceLanguage::German => GERMAN_PRONUNCIATIONS,
        VoiceLanguage::English => &[],
    };
    table
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(word))
        .map(|&(_, spoken)| spoken)
}

/// `v1.2.0` → `Version 1.2.0` / `version 1.2.0`; `v2` stays as it is.
pub(super) fn speak_version(core: &str, language: VoiceLanguage) -> Option<String> {
    let number = core.strip_prefix('v')?;
    let is_dotted = number.contains('.')
        && !number.contains("..")
        && number.starts_with(|c: char| c.is_ascii_digit())
        && number.ends_with(|c: char| c.is_ascii_digit())
        && number.chars().all(|c| c.is_ascii_digit() || c == '.');
    if !is_dotted {
        return None;
    }
    let word = match language {
        VoiceLanguage::German => "Version",
        VoiceLanguage::English => "version",
    };
    Some(format!("{word} {number}"))
}
