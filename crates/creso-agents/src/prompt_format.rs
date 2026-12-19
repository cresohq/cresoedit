//! Formats user prompts with inline and header context attachments.

use std::fmt::Write as _;
use std::path::Path;

use crate::{ChatMessage, ChatMessageRole, ContextAttachment};

mod changed_files;

pub use changed_files::{HANDOFF_CHANGED_FILES_LIMIT, HandoffFileChange};

/// Soft cap (UTF-8 bytes) for prior conversation text injected after an account switch.
pub const ACCOUNT_SWITCH_HANDOFF_BUDGET: usize = 48_000;

/// Formats a user prompt together with attached context chips into a clean prompt string.
///
/// Non-image attachments with a valid [`ContextAttachment::inline_range`] are expanded directly at
/// their exact position in `prompt`, preserving the user's prose order. Non-image attachments
/// without a valid inline range (including legacy stored messages) are listed in a leading
/// `"Attached workspace context:"` block, or a trailing one when the prompt starts with a slash
/// command so the agent still recognizes it. Image attachments are skipped here because protocols
/// transmit them as structured image content blocks.
pub fn format_prompt_with_attachments(prompt: &str, attachments: &[ContextAttachment]) -> String {
    let mut header_files: Vec<&ContextAttachment> = Vec::new();
    let mut inline_files: Vec<(usize, usize, &ContextAttachment)> = Vec::new();

    for att in attachments.iter().filter(|att| att.image.is_none()) {
        if let Some((start, end)) = att.inline_range
            && is_valid_inline_range(prompt, start, end)
        {
            inline_files.push((start, end, att));
        } else {
            header_files.push(att);
        }
    }

    inline_files.sort_by_key(|&(start, end, _)| (start, end));

    let mut accepted_inline: Vec<(usize, usize, &ContextAttachment)> =
        Vec::with_capacity(inline_files.len());
    let mut last_end = 0_usize;
    for (start, end, att) in inline_files {
        if start >= last_end {
            accepted_inline.push((start, end, att));
            last_end = end;
        } else {
            // Never silently drop an overlapping attachment; fall back to the header section.
            header_files.push(att);
        }
    }

    let body = if accepted_inline.is_empty() {
        prompt.to_owned()
    } else {
        expand_inline_attachments(prompt, &accepted_inline)
    };

    if header_files.is_empty() {
        return body;
    }

    let mut out = String::from("Attached workspace context:\n");
    for att in header_files {
        if att.prompt_skill
            && let Some(snippet) = &att.snippet
        {
            out.push_str(snippet);
            out.push('\n');
            continue;
        }
        let _ = write!(out, "- {}", att.path.display());
        if let Some((start, end)) = att.line_range {
            let _ = write!(out, " (lines {start}-{end})");
        }
        out.push('\n');
        if let Some(snippet) = &att.snippet
            && !snippet.trim().is_empty()
        {
            write_fenced_snippet(&mut out, snippet);
            out.push('\n');
        }
    }
    if starts_with_slash_command(&body) {
        // Agents only recognize a slash command at the very start of the prompt.
        let mut command = body;
        command.push_str("\n\n");
        command.push_str(out.trim_end());
        return command;
    }
    if !body.is_empty() {
        out.push('\n');
        out.push_str(&body);
    }
    out
}

fn starts_with_slash_command(text: &str) -> bool {
    text.strip_prefix('/')
        .and_then(|rest| rest.chars().next())
        .is_some_and(|ch| !ch.is_whitespace() && ch != '/')
}

const fn is_valid_inline_range(prompt: &str, start: usize, end: usize) -> bool {
    start < end
        && end <= prompt.len()
        && prompt.is_char_boundary(start)
        && prompt.is_char_boundary(end)
}

fn expand_inline_attachments(
    prompt: &str,
    inline_files: &[(usize, usize, &ContextAttachment)],
) -> String {
    let mut out = String::with_capacity(prompt.len());
    let mut cursor = 0_usize;
    let mut prev_was_block = false;

    for &(start, end, att) in inline_files {
        let between = prompt.get(cursor..start).unwrap_or("");
        let is_block = !att.prompt_skill && has_non_empty_snippet(att);

        if prev_was_block {
            if is_block && between.chars().all(|c| c == ' ' || c == '\t') {
                out.push_str("\n\n");
            } else {
                append_after_block(&mut out, between);
            }
        } else {
            out.push_str(between);
        }

        if att.prompt_skill {
            out.push_str(att.snippet.as_deref().unwrap_or_default());
        } else if is_block {
            trim_trailing_horizontal_spaces(&mut out);
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            write_inline_block_attachment(&mut out, att);
        } else {
            write_inline_file_reference(&mut out, att);
        }

        prev_was_block = is_block;
        cursor = end;
    }

    let tail = prompt.get(cursor..).unwrap_or("");
    if prev_was_block {
        append_after_block(&mut out, tail);
    } else {
        out.push_str(tail);
    }

    out
}

fn append_after_block(out: &mut String, segment: &str) {
    if segment.is_empty() {
        return;
    }
    if segment.starts_with('\n') {
        out.push_str(segment);
        return;
    }
    let trimmed = segment.trim_start_matches([' ', '\t']);
    if trimmed.is_empty() {
        return;
    }
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(trimmed);
}

fn trim_trailing_horizontal_spaces(out: &mut String) {
    let trimmed_len = out.trim_end_matches([' ', '\t']).len();
    out.truncate(trimmed_len);
}

fn has_non_empty_snippet(att: &ContextAttachment) -> bool {
    att.snippet
        .as_deref()
        .is_some_and(|snippet| !snippet.trim().is_empty())
}

fn is_clipboard_paste(att: &ContextAttachment) -> bool {
    att.path.starts_with("clipboard")
}

fn is_terminal_selection(att: &ContextAttachment) -> bool {
    att.path == Path::new("terminal")
}

fn write_inline_block_attachment(out: &mut String, att: &ContextAttachment) {
    if is_terminal_selection(att) {
        out.push_str("Terminal selection:\n");
    } else if !is_clipboard_paste(att) {
        let _ = write!(out, "`{}`", att.path.display());
        if let Some((start, end)) = att.line_range {
            let _ = write!(out, " (lines {start}-{end})");
        }
        out.push_str(":\n");
    }
    if let Some(snippet) = &att.snippet {
        write_fenced_snippet(out, snippet);
    }
}

fn write_inline_file_reference(out: &mut String, att: &ContextAttachment) {
    let _ = write!(out, "`{}`", att.path.display());
    if let Some((start, end)) = att.line_range {
        let _ = write!(out, " (lines {start}-{end})");
    }
}

fn write_fenced_snippet(out: &mut String, snippet: &str) {
    let fence = code_fence_for(snippet);
    out.push_str(&fence);
    out.push('\n');
    out.push_str(snippet);
    if !snippet.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(&fence);
}

/// Returns a backtick fence strictly longer than any contiguous backtick run in `snippet`.
fn code_fence_for(snippet: &str) -> String {
    let mut max_run = 0_usize;
    let mut current = 0_usize;
    for byte in snippet.bytes() {
        if byte == b'`' {
            current = current.saturating_add(1);
            max_run = max_run.max(current);
        } else {
            current = 0;
        }
    }
    "`".repeat(max_run.max(2).saturating_add(1))
}

/// Builds the wire prompt for the first turn after switching accounts mid-chat.
///
/// Remote session IDs are account-scoped, so the new CLI thread starts empty. This prepends a
/// truncated User/Assistant transcript so a short follow-up like "continue" still has context.
/// Returns `user_prompt` unchanged when there is no prior transcript to hand off.
pub fn format_account_switch_handoff<'a>(
    messages: impl IntoIterator<Item = &'a ChatMessage>,
    user_prompt: &str,
) -> String {
    format_handoff(
        messages,
        user_prompt,
        &[],
        "The chat account was switched. The CLI session is new and has no prior context. \
         Below is the conversation so far from the previous account. Continue from it and \
         follow the user's latest message at the end.\n\n",
    )
}

/// Seeds a fresh agent session with recent conversation text.
///
/// When `changed_files` is not empty, the files the earlier conversation already changed are
/// listed before the new prompt. Attachment positions are updated to refer to the current user
/// prompt inside the combined text.
pub fn format_history_handoff<'a>(
    messages: impl IntoIterator<Item = &'a ChatMessage>,
    user_prompt: &str,
    changed_files: &[HandoffFileChange],
    attachments: &mut [ContextAttachment],
) -> String {
    let prompt = format_handoff(
        messages,
        user_prompt,
        changed_files,
        "Below is an excerpt of the prior conversation for context. Continue from it and \
         follow the user's latest message at the end.\n\n",
    );
    let offset = prompt.len() - user_prompt.len();
    for attachment in attachments {
        attachment.inline_range = attachment
            .inline_range
            .filter(|&(start, end)| is_valid_inline_range(user_prompt, start, end))
            .map(|(start, end)| (offset + start, offset + end));
    }
    prompt
}

fn format_handoff<'a>(
    messages: impl IntoIterator<Item = &'a ChatMessage>,
    user_prompt: &str,
    changed_files: &[HandoffFileChange],
    introduction: &str,
) -> String {
    let turns = collect_handoff_turns(messages);
    if turns.is_empty() {
        return user_prompt.to_owned();
    }

    let (selected, truncated) = select_recent_turns(&turns, ACCOUNT_SWITCH_HANDOFF_BUDGET);
    let mut out = String::from(introduction);
    if truncated {
        out.push_str(
            "(Earlier turns were omitted to fit context limits; newest messages are kept.)\n\n",
        );
    }
    out.push_str("--- prior conversation ---\n\n");
    for (role, text) in selected {
        let _ = write!(out, "### {role}\n{text}\n\n");
    }
    out.push_str("--- end prior conversation ---\n\n");
    if let Some(section) = changed_files::format_changed_files_section(changed_files) {
        out.push_str(&section);
    }
    out.push_str("### User\n");
    out.push_str(user_prompt);
    out
}

fn collect_handoff_turns<'a>(
    messages: impl IntoIterator<Item = &'a ChatMessage>,
) -> Vec<(&'static str, &'a str)> {
    let mut turns = Vec::new();
    for message in messages {
        let role = match message.role {
            ChatMessageRole::User => "User",
            ChatMessageRole::Assistant => "Assistant",
            ChatMessageRole::System => continue,
        };
        let text = message.text.trim();
        if text.is_empty() {
            continue;
        }
        turns.push((role, text));
    }
    turns
}

fn select_recent_turns<'a>(
    turns: &[(&'static str, &'a str)],
    budget: usize,
) -> (Vec<(&'static str, &'a str)>, bool) {
    let mut selected_rev: Vec<(&'static str, &'a str)> = Vec::new();
    let mut used = 0_usize;
    let mut truncated = false;

    for &(role, text) in turns.iter().rev() {
        let cost = role.len().saturating_add(text.len()).saturating_add(8);
        if !selected_rev.is_empty() && used.saturating_add(cost) > budget {
            truncated = true;
            break;
        }
        if selected_rev.is_empty() && cost > budget {
            // Keep the longest suffix of the newest turn that fits rather than dropping everything.
            let max_len = budget.saturating_sub(role.len().saturating_add(8));
            let keep = longest_suffix_within(text, max_len);
            if keep.is_empty() {
                truncated = true;
                break;
            }
            selected_rev.push((role, keep));
            truncated = keep.len() < text.len();
            break;
        }
        selected_rev.push((role, text));
        used = used.saturating_add(cost);
    }

    selected_rev.reverse();
    (selected_rev, truncated)
}

/// Returns the longest suffix of `text` that is at most `max_len` bytes and starts on a char
/// boundary.
fn longest_suffix_within(text: &str, max_len: usize) -> &str {
    let mut start = text.len().saturating_sub(max_len);
    while !text.is_char_boundary(start) {
        start = start.saturating_add(1);
    }
    text.get(start..).unwrap_or_default()
}

#[cfg(test)]
mod tests;
