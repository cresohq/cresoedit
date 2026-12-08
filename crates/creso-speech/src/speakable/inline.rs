//! Word-level rules: what inside one Markdown line can be spoken.

/// Characters stripped from the front of a word before it is classified.
const LEADING_NOISE: &[char] = &[
    '"', '\'', '(', '[', '{', '<', '*', '_', '~', '„', '“', '‘', '«', '‹', '¿', '¡',
];
/// Characters stripped from the end of a word before it is classified.
const TRAILING_NOISE: &[char] = &[
    '"', '\'', ')', ']', '}', '>', '*', '_', '~', '“', '”', '’', '»', '›',
];
/// Clause punctuation that survives when the word in front of it is dropped.
const CLAUSE_PUNCTUATION: &[char] = &['.', ',', ';', ':', '!', '?'];
/// Lone symbols that a voice reads as a word.
const SPOKEN_SYMBOLS: &[&str] = &["&", "%", "+", "€", "$", "§"];
/// Longest word a voice is asked to read (longer runs are identifiers or noise).
const MAX_WORD_CHARS: usize = 40;

/// Turns one line of Markdown prose into speakable words.
pub(super) fn speak_line(line: &str) -> String {
    let without_code = strip_inline_code(line);
    let without_links = strip_links(&without_code);
    let without_tags = strip_html_tags(&without_links);
    let mut out = String::with_capacity(without_tags.len());
    for word in without_tags.split_whitespace() {
        let spoken = speak_word(word);
        if !spoken.is_empty() {
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(&spoken);
        }
    }
    out
}

/// Keeps a code span only when it is a single plain word (`cargo`, `Settings`).
fn strip_inline_code(line: &str) -> String {
    let chars: Vec<char> = line.chars().collect();
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    while let Some(&ch) = chars.get(i) {
        if ch != '`' {
            out.push(ch);
            i += 1;
            continue;
        }
        let ticks = run_length(&chars, i, '`');
        let content_start = i + ticks;
        let Some(close) = find_tick_run(&chars, content_start, ticks) else {
            // An unmatched backtick is just noise.
            i = content_start;
            out.push(' ');
            continue;
        };
        let content: String = chars
            .get(content_start..close)
            .unwrap_or_default()
            .iter()
            .collect();
        let content = content.trim();
        out.push(' ');
        if is_plain_word(content) {
            out.push_str(content);
            out.push(' ');
        }
        i = close + ticks;
    }
    out
}

fn run_length(chars: &[char], start: usize, ch: char) -> usize {
    chars
        .get(start..)
        .unwrap_or_default()
        .iter()
        .take_while(|&&c| c == ch)
        .count()
}

fn find_tick_run(chars: &[char], from: usize, ticks: usize) -> Option<usize> {
    let mut j = from;
    while j < chars.len() {
        let len = run_length(chars, j, '`');
        if len == ticks {
            return Some(j);
        }
        j += len.max(1);
    }
    None
}

/// A word a voice can read as it is: letters (and inner hyphens), not too long.
fn is_plain_word(word: &str) -> bool {
    let count = word.chars().count();
    (1..=24).contains(&count)
        && word.chars().all(|c| c.is_alphabetic() || c == '-')
        && word.chars().next().is_some_and(char::is_alphabetic)
        && !is_identifier(word)
}

/// `[label](url)` keeps the label, `![alt](url)` and `[^note]` go, `<https://…>` goes.
fn strip_links(line: &str) -> String {
    let chars: Vec<char> = line.chars().collect();
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    while let Some(&ch) = chars.get(i) {
        let is_image = ch == '!' && chars.get(i + 1) == Some(&'[');
        let label_start = if is_image { i + 1 } else { i };
        if chars.get(label_start) == Some(&'[')
            && let Some(label_end) = find_char(&chars, label_start + 1, ']')
        {
            let label: String = chars
                .get(label_start + 1..label_end)
                .unwrap_or_default()
                .iter()
                .collect();
            let target_end = match chars.get(label_end + 1) {
                Some('(') => find_char(&chars, label_end + 2, ')'),
                Some('[') => find_char(&chars, label_end + 2, ']'),
                _ => None,
            };
            let is_footnote = label.starts_with('^');
            if target_end.is_some() || is_footnote {
                if !is_image && !is_footnote {
                    out.push_str(&label);
                }
                i = target_end.unwrap_or(label_end) + 1;
                continue;
            }
        }
        out.push(ch);
        i += 1;
    }
    out
}

fn find_char(chars: &[char], from: usize, target: char) -> Option<usize> {
    chars
        .get(from..)?
        .iter()
        .position(|&c| c == target)
        .map(|offset| from + offset)
}

/// Removes `<tag …>` and `</tag>` (HTML in Markdown) and `<https://…>` autolinks.
fn strip_html_tags(line: &str) -> String {
    let chars: Vec<char> = line.chars().collect();
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    while let Some(&ch) = chars.get(i) {
        // `Vec<i64>` is a generic, not a tag: tags do not stick to a word.
        let glued = i > 0 && chars.get(i - 1).is_some_and(|c| c.is_alphanumeric());
        if ch == '<'
            && !glued
            && let Some(end) = find_char(&chars, i + 1, '>')
        {
            let inner: String = chars.get(i + 1..end).unwrap_or_default().iter().collect();
            let tag = inner.trim_start_matches('/');
            if tag.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) && !inner.contains(' ')
                || tag.contains("://")
                || tag.starts_with("www.")
            {
                out.push(' ');
                i = end + 1;
                continue;
            }
        }
        out.push(ch);
        i += 1;
    }
    out
}

/// Speaks one whitespace-separated word, or drops it (keeping clause punctuation).
fn speak_word(word: &str) -> String {
    let trimmed_front = word.trim_start_matches(LEADING_NOISE);
    let (core, punctuation) = split_trailing(trimmed_front);
    let spoken = speak_core(core);
    let mut out = spoken;
    if let Some(mark) = punctuation {
        out.push(mark);
    }
    out
}

/// Splits `word` into its core and the clause punctuation it ends with.
fn split_trailing(word: &str) -> (&str, Option<char>) {
    let mut mark = None;
    let mut core = word;
    loop {
        let before = core;
        core = core.trim_end_matches(TRAILING_NOISE);
        if let Some(last) = core.chars().last()
            && CLAUSE_PUNCTUATION.contains(&last)
        {
            // Keep the outermost mark: "it." / "it?!" → '.' / '?'.
            if mark.is_none() || matches!(last, '?' | '!') {
                mark = Some(last);
            }
            core = core.get(..core.len() - last.len_utf8()).unwrap_or_default();
        }
        if core == before {
            break;
        }
    }
    (core, mark)
}

fn speak_core(core: &str) -> String {
    // German optional endings: `Datei(en)`, `Test(s)` → the base word.
    let core = optional_ending_base(core).unwrap_or(core);
    if core.is_empty() || is_url(core) || is_path(core) || is_identifier(core) || is_hash(core) {
        return String::new();
    }
    if matches!(core, "—" | "–" | "-" | "->" | "=>" | "→") {
        return String::from(",");
    }
    let cleaned: String = core
        .chars()
        .map(|c| match c {
            '*' | '_' | '~' | '`' | '|' | '/' | '\\' | '[' | ']' | '(' | ')' | '{' | '}' => ' ',
            c if is_emoji(c) => ' ',
            c => c,
        })
        .collect();
    let cleaned = cleaned.trim().trim_start_matches('#').trim();
    if cleaned.chars().count() > MAX_WORD_CHARS {
        return String::new();
    }
    if !cleaned.chars().any(char::is_alphanumeric) && !SPOKEN_SYMBOLS.contains(&cleaned) {
        return String::new();
    }
    cleaned.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `Datei(en` (the closing `)` is already trimmed) → `Datei`.
fn optional_ending_base(core: &str) -> Option<&str> {
    let (base, ending) = core.split_once('(')?;
    let ending_len = ending.chars().count();
    ((1..=3).contains(&ending_len)
        && ending.chars().all(char::is_lowercase)
        && base.chars().count() >= 2
        && base.chars().all(char::is_alphabetic))
    .then_some(base)
}

fn is_url(core: &str) -> bool {
    let lower = core.to_ascii_lowercase();
    [
        "http://", "https://", "ftp://", "file://", "mailto:", "www.",
    ]
    .iter()
    .any(|prefix| lower.starts_with(prefix))
}

/// File paths (`src/main.rs`, `~/.config`, `C:\x`) and file names (`Cargo.toml`).
fn is_path(core: &str) -> bool {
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
    has_file_extension(core)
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

/// Code identifiers: `snake_case`, `a::b`, calls, generics, and `camelCaseWithHumps`.
pub(super) fn is_identifier(core: &str) -> bool {
    let chars: Vec<char> = core.chars().collect();
    let inner_underscore = chars.windows(3).any(
        |w| matches!(w, [a, '_', b] if a.is_alphanumeric() || *a == '_' || b.is_alphanumeric()),
    );
    if inner_underscore || core.contains("::") || core.contains("->") || core.contains("=>") {
        return true;
    }
    if chars
        .iter()
        .any(|c| matches!(c, '(' | ')' | '<' | '>' | '{' | '}' | '=' | ';' | '@'))
        && chars.iter().any(|c| c.is_alphanumeric())
        && chars.len() > 1
    {
        return true;
    }
    // Two or more lower→upper humps: `TtsModelSpec`, `prepareSpeakableText`.
    // A single hump stays speakable: `GitHub`, `CresoEdit`, `iPhone`.
    let humps = chars
        .windows(2)
        .filter(|w| matches!(w, [a, b] if a.is_lowercase() && b.is_uppercase()))
        .count();
    humps >= 2
}

/// Commit hashes and similar hex runs (`3c350f9`, `fd270eb3d1eb…`).
fn is_hash(core: &str) -> bool {
    core.chars().count() >= 7
        && core.chars().all(|c| c.is_ascii_hexdigit())
        && core.chars().any(|c| c.is_ascii_digit())
        && core.chars().any(|c| c.is_ascii_alphabetic())
}

/// Emoji, pictographs, arrows, box drawing, and the joiners that glue emoji together.
pub(super) const fn is_emoji(c: char) -> bool {
    matches!(
        c as u32,
        0x1F000..=0x1FAFF
            | 0x2190..=0x21FF
            | 0x2300..=0x23FF
            | 0x2500..=0x27BF
            | 0x2B00..=0x2BFF
            | 0xFE00..=0xFE0F
            | 0x200D
            | 0x20E3
            | 0xE0020..=0xE007F
    )
}
