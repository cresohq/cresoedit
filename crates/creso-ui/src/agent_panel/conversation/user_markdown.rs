//! Decides how the body of an own chat message is shown.
//!
//! User messages render as Markdown, but a prompt such as `1.` or `#` is only Markdown syntax
//! (an empty list item or heading) and would draw as nothing. Such bodies are shown as the
//! raw typed text instead.

/// How a Markdown block of an own chat message is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum UserBodyDisplay {
    /// Render the text as Markdown (lists, code, links, …).
    Markdown,
    /// Show the text exactly as typed, because its Markdown has no visible content.
    Raw,
}

/// Picks how an own chat message block is shown: raw text when its Markdown would draw nothing.
pub(super) fn user_body_display(text: &str) -> UserBodyDisplay {
    if markdown_renders_blank(text) {
        UserBodyDisplay::Raw
    } else {
        UserBodyDisplay::Markdown
    }
}

/// Whether `text` consists only of Markdown block syntax without any visible content: empty list
/// items (`-`, `*`, `+`, `1.`, `1)`), empty headings (`#`), empty quotes (`>`), thematic breaks
/// (`---`, `***`, `___`), and empty code fences. Stops at the first line with content, so normal
/// messages cost only a look at their first line.
pub(super) fn markdown_renders_blank(text: &str) -> bool {
    let mut open_fence: Option<char> = None;
    for line in text.lines() {
        let line = line.trim();
        if let Some(fence) = fence_char(line) {
            match open_fence {
                None => open_fence = Some(fence),
                Some(open) if open == fence => open_fence = None,
                // A different fence inside a code block is code content.
                Some(_) => return false,
            }
            continue;
        }
        if open_fence.is_some() {
            if !line.is_empty() {
                return false;
            }
            continue;
        }
        let rest = strip_block_markers(line);
        if !rest.is_empty() && !is_thematic_break(rest) {
            return false;
        }
    }
    true
}

/// The fence character when `line` opens or closes a fenced code block (three or more `` ` `` or `~`).
fn fence_char(line: &str) -> Option<char> {
    let first = line.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let run = line.chars().take_while(|&c| c == first).count();
    (run >= 3).then_some(first)
}

/// Removes leading quote, heading, and list markers, leaving the line's content.
fn strip_block_markers(mut line: &str) -> &str {
    loop {
        let next = strip_one_marker(line).map(str::trim_start);
        match next {
            Some(rest) if rest.len() < line.len() => line = rest,
            _ => return line,
        }
    }
}

fn strip_one_marker(line: &str) -> Option<&str> {
    if let Some(rest) = line.strip_prefix('>') {
        return Some(rest);
    }
    let hashes = line.chars().take_while(|&c| c == '#').count();
    if (1..=6).contains(&hashes) {
        return line.get(hashes..).filter(|rest| ends_marker(rest));
    }
    if let Some(rest) = line.strip_prefix(['-', '*', '+']) {
        return ends_marker(rest).then_some(rest);
    }
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    if (1..=9).contains(&digits) {
        return line
            .get(digits..)
            .and_then(|rest| rest.strip_prefix(['.', ')']))
            .filter(|rest| ends_marker(rest));
    }
    None
}

/// A block marker must be followed by whitespace or the end of the line.
fn ends_marker(rest: &str) -> bool {
    rest.chars().next().is_none_or(char::is_whitespace)
}

/// `---`, `***`, `___` (spaces allowed between the characters).
fn is_thematic_break(line: &str) -> bool {
    let mut chars = line.chars().filter(|c| !c.is_whitespace());
    let Some(first) = chars.next().filter(|c| matches!(c, '-' | '*' | '_')) else {
        return false;
    };
    let mut count = 1;
    for c in chars {
        if c != first {
            return false;
        }
        count += 1;
    }
    count >= 3
}

#[cfg(test)]
mod tests;
