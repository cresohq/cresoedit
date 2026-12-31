//! Makes file extensions pronounceable just before synthesis, once the language is known.
//!
//! Without this, models try to pronounce `.rs` or `.kt` as a syllable instead of spelling them.

use std::borrow::Cow;

use crate::phrases::Language;

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// Spell each character individually (`rs` -> `R S`).
    Spell,
    /// Pronounce as a word after the dot word (`toml` -> `Punkt toml`).
    Word,
}

/// Rewrites file extensions such as `read aloud.rs` or `.kt` so the voice speaks the dot and
/// spells unpronounceable extensions letter by letter.
pub(super) fn rewrite(text: &str, language: Option<Language>) -> Cow<'_, str> {
    if !text.contains('.') {
        return Cow::Borrowed(text);
    }
    let dot = dot_word(language);
    let mut out = String::new();
    let mut copied = 0_usize;
    let mut pos = 0_usize;
    while let Some(rel) = text.get(pos..).and_then(|rest| rest.find('.')) {
        let dot_idx = pos + rel;
        let after_dot = text.get(dot_idx + 1..).unwrap_or_default();
        let ext_len = after_dot
            .bytes()
            .take_while(u8::is_ascii_alphanumeric)
            .count();
        let ext = after_dot.get(..ext_len).unwrap_or_default();
        let tail = after_dot.get(ext_len..).unwrap_or_default();
        let before = text.get(..dot_idx).unwrap_or_default();

        if let Some(kind) = match_extension(before, ext, tail) {
            out.push_str(text.get(copied..dot_idx).unwrap_or_default());
            if needs_leading_space(before) {
                out.push(' ');
            }
            out.push_str(dot);
            out.push(' ');
            match kind {
                Kind::Spell => spell(&mut out, ext),
                Kind::Word => out.push_str(ext),
            }
            copied = dot_idx + 1 + ext_len;
            pos = copied;
        } else {
            pos = dot_idx + 1;
        }
    }
    if out.is_empty() {
        return Cow::Borrowed(text);
    }
    out.push_str(text.get(copied..).unwrap_or_default());
    Cow::Owned(out)
}

const fn dot_word(language: Option<Language>) -> &'static str {
    match language {
        Some(Language::German) => "Punkt",
        Some(Language::English) | None => "dot",
        Some(Language::French) => "point",
        Some(Language::Spanish | Language::Italian) => "punto",
        Some(Language::Portuguese) => "ponto",
        Some(Language::Russian) => "точка",
        Some(Language::Chinese) => "点",
        Some(Language::Japanese) => "ドット",
        Some(Language::Korean) => "점",
    }
}

fn match_extension(before: &str, ext: &str, tail: &str) -> Option<Kind> {
    if !has_extension_case(ext) {
        return None;
    }
    let kind = extension_kind(ext)?;
    if !has_valid_before(before, ext.len()) || !has_valid_tail(tail) {
        return None;
    }
    Some(kind)
}

/// Real file extensions are lowercase (`rs`, `toml`) or all-caps (`PDF`, `RS`), never `TitleCase`.
fn has_extension_case(ext: &str) -> bool {
    if ext.is_empty() {
        return false;
    }
    let all_lower = ext
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit());
    let all_upper = ext.len() >= 2
        && ext
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
    all_lower || all_upper
}

fn has_valid_before(before: &str, ext_len: usize) -> bool {
    let stem_len = before
        .bytes()
        .rev()
        .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        .count();
    if ext_len == 1 {
        // Avoid matching abbreviations like "z.B." or "a.c." — require a real stem.
        return stem_len >= 2;
    }
    if stem_len >= 1 {
        return true;
    }
    // Standalone extension or dotfile such as ".rs" or ".env".
    before.chars().next_back().is_none_or(|ch| {
        ch.is_whitespace() || matches!(ch, '"' | '\'' | '„' | '“' | '«' | '(' | '[')
    })
}

fn has_valid_tail(tail: &str) -> bool {
    let Some(next) = tail.chars().next() else {
        return true;
    };
    if next.is_whitespace()
        || matches!(
            next,
            ',' | ';'
                | ':'
                | '!'
                | '?'
                | ')'
                | ']'
                | '}'
                | '"'
                | '\''
                | '”'
                | '»'
                | '’'
                | '。'
                | '，'
                | '、'
                | '）'
                | '」'
                | '』'
        )
    {
        return true;
    }
    if next == '.' {
        let rest = tail.get(1..).unwrap_or_default();
        let next_ext_len = rest.bytes().take_while(u8::is_ascii_alphanumeric).count();
        if next_ext_len == 0 {
            // Sentence-ending period right after the filename ("See lib.rs.").
            return true;
        }
        // Chained extension such as "build.gradle.kts" or "archive.tar.gz".
        let next_ext = rest.get(..next_ext_len).unwrap_or_default();
        return has_extension_case(next_ext) && extension_kind(next_ext).is_some();
    }
    false
}

fn needs_leading_space(before: &str) -> bool {
    before.chars().next_back().is_some_and(|ch| {
        !ch.is_whitespace() && !matches!(ch, '"' | '\'' | '„' | '“' | '«' | '(' | '[')
    })
}

fn spell(out: &mut String, ext: &str) {
    for (index, byte) in ext.bytes().enumerate() {
        if index != 0 {
            out.push(' ');
        }
        out.push(char::from(byte.to_ascii_uppercase()));
    }
}

fn extension_kind(ext: &str) -> Option<Kind> {
    let lower = ext.to_ascii_lowercase();
    match lower.as_str() {
        // Single-letter (only matched after a stem of >= 2 chars) and multi-letter spelled extensions.
        "c" | "h" | "m" | "r" | "d" | "s" | "v" | "rs" | "ts" | "tsx" | "js" | "jsx" | "mjs"
        | "cjs" | "mts" | "cts" | "py" | "md" | "mdx" | "sh" | "zsh" | "kt" | "kts" | "cs"
        | "fs" | "rb" | "cc" | "hh" | "mm" | "cpp" | "hpp" | "cxx" | "hxx" | "pl" | "pm" | "ml"
        | "mli" | "ex" | "exs" | "php" | "sql" | "css" | "scss" | "svg" | "png" | "jpg" | "gif"
        | "pdf" | "xml" | "yml" | "html" | "htm" | "txt" | "csv" | "tsv" | "cfg" | "ini"
        | "env" | "apk" | "ipa" | "dmg" | "pkg" | "deb" | "rpm" | "dll" | "exe" | "bat" | "ps1"
        | "mp3" | "mp4" | "gz" | "xz" | "bz2" | "tgz" | "zst" | "so" | "db" | "rst" | "tex"
        | "ico" | "bmp" | "pem" | "crt" | "asm" | "obj" | "elf" | "pdb" => Some(Kind::Spell),
        // Pronounceable file extensions: speak the dot word, keep the extension as a word.
        "toml" | "json" | "jsonc" | "jsonl" | "yaml" | "java" | "swift" | "dart" | "zig"
        | "nim" | "lua" | "vue" | "svelte" | "astro" | "wasm" | "lock" | "log" | "conf"
        | "gradle" | "plist" | "diff" | "patch" | "zip" | "tar" | "webp" | "jpeg" | "tiff"
        | "flac" | "opus" | "webm" | "woff" | "sass" | "less" | "proto" | "cmake" | "nix"
        | "fish" | "bash" | "go" | "xcconfig" => Some(Kind::Word),
        _ => None,
    }
}
