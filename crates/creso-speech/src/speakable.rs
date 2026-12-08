//! Turns an agent's Markdown reply into text a voice can read out.
//!
//! Code blocks, long inline code, tables, URLs, emoji, and identifiers are left
//! out; file names, paths (as their last segment), numbers, and short terms are
//! spoken in the voice's language; links keep their label; headings, list items,
//! and paragraphs each become a sentence so the voice pauses between them.

mod inline;
mod terms;

use crate::tts_models::VoiceLanguage;
use inline::speak_line;

/// Hard cap so a huge agent dump cannot pin the CPU for minutes.
const MAX_SPEAK_CHARS: usize = 6_000;
/// Punctuation that already ends a spoken block.
const BLOCK_END: &[char] = &['.', '!', '?', ':', ';'];

/// Prepares Markdown for a voice speaking `language`. Pure: no I/O, same input →
/// same output.
#[must_use]
pub fn prepare_speakable_text(text: &str, language: VoiceLanguage) -> String {
    let mut out = String::new();
    for block in markdown_blocks(text) {
        let spoken = tidy(&speak_line(&block, language));
        if !spoken.chars().any(char::is_alphanumeric) {
            continue;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(&spoken);
        if spoken.ends_with(',') {
            out.pop();
        }
        if !out.ends_with(BLOCK_END) {
            out.push('.');
        }
        if out.len() >= MAX_SPEAK_CHARS {
            return truncate_at_sentence(&out, MAX_SPEAK_CHARS);
        }
    }
    out
}

/// Splits Markdown into speakable blocks (paragraphs, headings, list items).
///
/// Fenced code, tables, and horizontal rules are dropped; heading, list, quote,
/// and task markers are removed from the block text.
fn markdown_blocks(text: &str) -> Vec<String> {
    let lines: Vec<&str> = text.lines().collect();
    let mut blocks = Vec::new();
    let mut paragraph = String::new();
    let mut fence: Option<char> = None;
    let mut in_table = false;

    for (index, raw) in lines.iter().enumerate() {
        let line = strip_quote_markers(raw.trim());
        if let Some(marker) = fence {
            if line.starts_with(&[marker; 3][..]) {
                fence = None;
            }
            continue;
        }
        if line.starts_with("```") || line.starts_with("~~~") {
            flush(&mut paragraph, &mut blocks);
            fence = line.chars().next();
            continue;
        }
        let next = lines.get(index + 1).map(|l| strip_quote_markers(l.trim()));
        if is_table_row(line, next, in_table) {
            flush(&mut paragraph, &mut blocks);
            in_table = true;
            continue;
        }
        in_table = false;
        if line.is_empty() || is_horizontal_rule(line) {
            flush(&mut paragraph, &mut blocks);
            continue;
        }
        if let Some(heading) = strip_heading(line) {
            flush(&mut paragraph, &mut blocks);
            blocks.push(heading.to_owned());
            continue;
        }
        if let Some(item) = strip_list_marker(line) {
            flush(&mut paragraph, &mut blocks);
            paragraph.push_str(item);
            continue;
        }
        if !paragraph.is_empty() {
            paragraph.push(' ');
        }
        paragraph.push_str(line);
    }
    flush(&mut paragraph, &mut blocks);
    blocks
}

fn flush(paragraph: &mut String, blocks: &mut Vec<String>) {
    if !paragraph.trim().is_empty() {
        blocks.push(std::mem::take(paragraph));
    }
    paragraph.clear();
}

fn strip_quote_markers(line: &str) -> &str {
    let mut rest = line;
    while let Some(after) = rest.strip_prefix('>') {
        rest = after.trim_start();
    }
    rest
}

/// `|`-rows, the `---|---` separator, and the header row in front of a separator.
fn is_table_row(line: &str, next: Option<&str>, in_table: bool) -> bool {
    if line.starts_with('|') || is_table_separator(line) {
        return true;
    }
    line.contains('|') && (in_table || next.is_some_and(is_table_separator))
}

fn is_table_separator(line: &str) -> bool {
    line.contains('-')
        && line.contains('|')
        && line
            .chars()
            .all(|c| matches!(c, '|' | '-' | ':' | ' ' | '\t'))
}

fn is_horizontal_rule(line: &str) -> bool {
    let marks: String = line.chars().filter(|c| !c.is_whitespace()).collect();
    marks.chars().count() >= 3
        && ["-", "*", "_"]
            .iter()
            .any(|mark| marks.chars().all(|c| c.to_string() == *mark))
}

fn strip_heading(line: &str) -> Option<&str> {
    let hashes = line.chars().take_while(|&c| c == '#').count();
    if !(1..=6).contains(&hashes) {
        return None;
    }
    let rest = line.get(hashes..)?;
    if !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
        return None;
    }
    Some(rest.trim().trim_end_matches('#').trim())
}

/// Removes `- `, `* `, `+ `, `1. `, `1) ` and a following `[ ]`/`[x]` task box.
fn strip_list_marker(line: &str) -> Option<&str> {
    let after_bullet = ["- ", "* ", "+ "]
        .iter()
        .find_map(|bullet| line.strip_prefix(bullet))
        .or_else(|| {
            let digits = line.chars().take_while(char::is_ascii_digit).count();
            if digits == 0 || digits > 3 {
                return None;
            }
            let rest = line.get(digits..)?;
            rest.strip_prefix(". ").or_else(|| rest.strip_prefix(") "))
        })?;
    let item = after_bullet.trim_start();
    let item = ["[ ] ", "[x] ", "[X] "]
        .iter()
        .find_map(|task| item.strip_prefix(task))
        .unwrap_or(item);
    Some(item.trim())
}

/// Collapses spacing around punctuation left behind by dropped words.
fn tidy(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        let is_mark = matches!(ch, '.' | ',' | ';' | ':' | '!' | '?');
        if is_mark {
            while out.ends_with(' ') {
                out.pop();
            }
            // Drop marks at the start and doubled marks (", ," → ",", ",." → ".").
            let Some(prev) = out.chars().last() else {
                continue;
            };
            if matches!(prev, '.' | ',' | ';' | ':' | '!' | '?') {
                if prev == ',' && ch != ',' {
                    out.pop();
                    out.push(ch);
                }
                continue;
            }
            out.push(ch);
        } else if ch.is_whitespace() {
            if !out.is_empty() && !out.ends_with(' ') {
                out.push(' ');
            }
        } else {
            out.push(ch);
        }
    }
    out.trim().to_owned()
}

/// Cuts `text` to at most `max` bytes, at the last sentence end when there is one.
fn truncate_at_sentence(text: &str, max: usize) -> String {
    let mut end = max.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let head = text.get(..end).unwrap_or_default();
    let cut = head
        .rfind(['.', '!', '?'])
        .map(|idx| idx + 1)
        .or_else(|| head.rfind(' '))
        .unwrap_or(head.len());
    let mut out = head.get(..cut).unwrap_or(head).trim_end().to_owned();
    if !out.ends_with(BLOCK_END) {
        out.push('.');
    }
    out
}

#[cfg(test)]
mod tests;
