//! Formats user prompts with inline and header context attachments.

use std::fmt::Write as _;
use std::path::Path;

use crate::{ChatMessage, ChatMessageRole, ContextAttachment};

/// Soft cap (UTF-8 bytes) for prior conversation text injected after an account switch.
pub const ACCOUNT_SWITCH_HANDOFF_BUDGET: usize = 48_000;

/// Formats a user prompt together with attached context chips into a clean prompt string.
///
/// Non-image attachments with a valid [`ContextAttachment::inline_range`] are expanded directly at
/// their exact position in `prompt`, preserving the user's prose order. Non-image attachments
/// without a valid inline range (including legacy stored messages) are listed in a leading
/// `"Attached workspace context:"` block. Image attachments are skipped here because protocols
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
    if !body.is_empty() {
        out.push('\n');
        out.push_str(&body);
    }
    out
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
        "The chat account was switched. The CLI session is new and has no prior context. \
         Below is the conversation so far from the previous account. Continue from it and \
         follow the user's latest message at the end.\n\n",
    )
}

/// Seeds a fresh agent session with recent conversation text. Attachment positions are updated
/// to refer to the current user prompt inside the combined text.
pub fn format_history_handoff<'a>(
    messages: impl IntoIterator<Item = &'a ChatMessage>,
    user_prompt: &str,
    attachments: &mut [ContextAttachment],
) -> String {
    let prompt = format_handoff(
        messages,
        user_prompt,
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
            // Keep a suffix of the newest turn rather than dropping everything.
            let keep = text
                .char_indices()
                .rev()
                .find_map(|(idx, _)| {
                    let suffix = text.get(idx..)?;
                    let suffix_cost = role.len().saturating_add(suffix.len()).saturating_add(8);
                    (suffix_cost <= budget).then_some(suffix)
                })
                .unwrap_or("");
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

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use proptest::prelude::*;

    use super::*;

    fn attachment(
        label: &str,
        path: &str,
        line_range: Option<(usize, usize)>,
        snippet: Option<&str>,
        inline_range: Option<(usize, usize)>,
    ) -> ContextAttachment {
        ContextAttachment {
            label: label.to_owned(),
            path: PathBuf::from(path),
            line_range,
            snippet: snippet.map(ToOwned::to_owned),
            image: None,
            prompt_skill: false,
            inline_range,
        }
    }

    #[test]
    fn expands_saved_skills_as_prompt_text_in_place() {
        let prompt = "Änderung\n@review\nFocus on tests.";
        let start = "Änderung\n".len();
        let mut skill = attachment(
            "review",
            "",
            None,
            Some("Read the diff.\n\nList findings."),
            Some((start, start + "@review".len())),
        );
        skill.prompt_skill = true;
        assert_eq!(
            format_prompt_with_attachments(prompt, &[skill]),
            "Änderung\nRead the diff.\n\nList findings.\nFocus on tests."
        );
    }

    #[test]
    fn formats_prompt_with_code_context_chips() {
        let attachments = vec![attachment(
            "main.rs:10-12",
            "src/main.rs",
            Some((10, 12)),
            Some("fn main() {}"),
            None,
        )];
        let combined = format_prompt_with_attachments("Explain this.", &attachments);
        assert!(combined.contains("src/main.rs (lines 10-12)"));
        assert!(combined.contains("fn main() {}"));
        assert!(combined.ends_with("Explain this."));
    }

    #[test]
    fn formats_attachment_without_prompt_text() {
        let att = attachment("main.rs", "src/main.rs", None, None, None);
        assert_eq!(
            format_prompt_with_attachments("", &[att]),
            "Attached workspace context:\n- src/main.rs\n"
        );
    }

    #[test]
    fn expands_multiple_inline_pasted_texts_at_their_exact_positions() -> Result<(), &'static str> {
        let prompt = "Ich habe diesen Fehler: @error (52 lines) und meine Config sieht so aus: @cargo (45 lines) warum klappt das nicht?";
        let err_start = prompt
            .find("@error (52 lines)")
            .ok_or("missing error token")?;
        let err_end = err_start + "@error (52 lines)".len();
        let cfg_start = prompt
            .find("@cargo (45 lines)")
            .ok_or("missing cargo token")?;
        let cfg_end = cfg_start + "@cargo (45 lines)".len();

        let attachments = vec![
            attachment(
                "error (52 lines)",
                "clipboard/error.txt",
                Some((1, 52)),
                Some("Error: build failed\nexit code 1"),
                Some((err_start, err_end)),
            ),
            attachment(
                "cargo (45 lines)",
                "clipboard/cargo.txt",
                Some((1, 45)),
                Some("[package]\nname = \"demo\""),
                Some((cfg_start, cfg_end)),
            ),
        ];

        let expanded = format_prompt_with_attachments(prompt, &attachments);
        assert_eq!(
            expanded,
            "Ich habe diesen Fehler:\n```\nError: build failed\nexit code 1\n```\nund meine Config sieht so aus:\n```\n[package]\nname = \"demo\"\n```\nwarum klappt das nicht?"
        );
        Ok(())
    }

    #[test]
    fn expands_inline_file_references_and_editor_snippets_in_order() -> Result<(), &'static str> {
        let prompt = "Refactor @parser.rs to match @lexer.rs:10-12 please";
        let p_start = prompt.find("@parser.rs").ok_or("missing parser")?;
        let p_end = p_start + "@parser.rs".len();
        let l_start = prompt.find("@lexer.rs:10-12").ok_or("missing lexer")?;
        let l_end = l_start + "@lexer.rs:10-12".len();

        let attachments = vec![
            attachment(
                "parser.rs",
                "src/parser.rs",
                None,
                None,
                Some((p_start, p_end)),
            ),
            attachment(
                "lexer.rs:10-12",
                "src/lexer.rs",
                Some((10, 12)),
                Some("fn next_token() {}"),
                Some((l_start, l_end)),
            ),
        ];

        let expanded = format_prompt_with_attachments(prompt, &attachments);
        assert_eq!(
            expanded,
            "Refactor `src/parser.rs` to match\n`src/lexer.rs` (lines 10-12):\n```\nfn next_token() {}\n```\nplease"
        );
        Ok(())
    }

    #[test]
    fn uses_longer_fence_when_pasted_snippet_contains_backticks() {
        let prompt = "Check @md (42 lines)";
        let start = "Check ".len();
        let end = prompt.len();
        let att = attachment(
            "md (42 lines)",
            "clipboard/md.txt",
            Some((1, 42)),
            Some("```rust\nfn main() {}\n```"),
            Some((start, end)),
        );
        let expanded = format_prompt_with_attachments(prompt, &[att]);
        assert_eq!(expanded, "Check\n````\n```rust\nfn main() {}\n```\n````");
    }

    #[test]
    fn separates_back_to_back_inline_blocks_with_blank_line() {
        let prompt = "@a @b";
        let attachments = vec![
            attachment(
                "a",
                "clipboard/a.txt",
                Some((1, 50)),
                Some("first"),
                Some((0, 2)),
            ),
            attachment(
                "b",
                "clipboard/b.txt",
                Some((1, 50)),
                Some("second"),
                Some((3, 5)),
            ),
        ];
        assert_eq!(
            format_prompt_with_attachments(prompt, &attachments),
            "```\nfirst\n```\n\n```\nsecond\n```"
        );
    }

    #[test]
    fn falls_back_to_header_section_for_invalid_or_overlapping_inline_ranges() {
        let prompt = "Über @a";
        let attachments = vec![
            // Byte 1 splits the multibyte 'Ü' character -> invalid boundary.
            attachment("bad", "src/bad.rs", None, None, Some((1, 3))),
            attachment("ok", "src/ok.rs", None, None, Some((6, 8))),
            // Overlaps `ok` -> falls back to header instead of being dropped.
            attachment("overlap", "src/overlap.rs", None, None, Some((7, 8))),
        ];
        let expanded = format_prompt_with_attachments(prompt, &attachments);
        assert!(expanded.starts_with("Attached workspace context:\n"));
        assert!(expanded.contains("- src/bad.rs\n"));
        assert!(expanded.contains("- src/overlap.rs\n"));
        assert!(expanded.ends_with("\nÜber `src/ok.rs`"));
    }

    proptest! {
        #[test]
        fn never_panics_on_arbitrary_prompt_and_ranges(
            prompt in ".{0,120}",
            ranges in prop::collection::vec((0usize..150, 0usize..150), 0..6),
        ) {
            let attachments: Vec<ContextAttachment> = ranges
                .into_iter()
                .enumerate()
                .map(|(i, (s, e))| {
                    attachment(
                        &format!("chip-{i}"),
                        &format!("clipboard/chip-{i}.txt"),
                        Some((1, 45)),
                        Some("body"),
                        Some((s, e)),
                    )
                })
                .collect();
            let formatted = format_prompt_with_attachments(&prompt, &attachments);
            prop_assert!(formatted.is_empty() || !formatted.is_empty());
            for i in 0..attachments.len() {
                let _ = i;
                prop_assert!(formatted.contains("body"));
            }
        }
    }

    fn chat_message(id: u64, role: ChatMessageRole, text: &str) -> ChatMessage {
        ChatMessage {
            id,
            role,
            text: text.to_owned(),
            thinking: String::new(),
            tool_calls: Vec::new(),
            context_chips: Vec::new(),
            checkpoint: None,
            plan: None,
            is_streaming: false,
        }
    }

    #[test]
    fn account_switch_handoff_returns_prompt_when_no_transcript() {
        let system = chat_message(1, ChatMessageRole::System, "notice");
        let empty = chat_message(2, ChatMessageRole::Assistant, "   ");
        assert_eq!(
            format_account_switch_handoff([&system, &empty], "continue"),
            "continue"
        );
    }

    #[test]
    fn account_switch_handoff_skips_system_and_keeps_user_prompt_last() {
        let messages = [
            chat_message(1, ChatMessageRole::System, "switched"),
            chat_message(2, ChatMessageRole::User, "Fix the parser"),
            chat_message(3, ChatMessageRole::Assistant, "Updated parse.rs"),
        ];
        let wire = format_account_switch_handoff(&messages, "continue");
        assert!(wire.contains("account was switched"));
        assert!(wire.contains("### User\nFix the parser"));
        assert!(wire.contains("### Assistant\nUpdated parse.rs"));
        assert!(!wire.contains("### System"));
        assert!(wire.ends_with("### User\ncontinue"));
        assert!(!wire.contains("omitted to fit"));
    }

    #[test]
    fn account_switch_handoff_keeps_newest_turns_within_budget() {
        let old = "x".repeat(40_000);
        let recent_user = "newest user turn";
        let recent_assistant = "newest assistant turn";
        let messages = [
            chat_message(1, ChatMessageRole::User, &old),
            chat_message(2, ChatMessageRole::Assistant, &old),
            chat_message(3, ChatMessageRole::User, recent_user),
            chat_message(4, ChatMessageRole::Assistant, recent_assistant),
        ];
        let wire = format_account_switch_handoff(&messages, "continue");
        assert!(wire.contains("omitted to fit"));
        assert!(wire.contains(recent_user));
        assert!(wire.contains(recent_assistant));
        assert!(wire.ends_with("### User\ncontinue"));
        // Oldest bulk turns should be dropped first.
        assert!(!wire.contains(&format!("### User\n{old}")));
    }

    #[test]
    fn history_handoff_keeps_inline_attachments_in_the_current_prompt() {
        let previous = chat_message(1, ChatMessageRole::User, "Previous request");
        let prompt = "Ändere TOKEN bitte";
        let start = "Ändere ".len();
        let mut attachments = [ContextAttachment {
            label: String::from("src/main.rs"),
            path: "src/main.rs".into(),
            line_range: None,
            snippet: None,
            image: None,
            prompt_skill: false,
            inline_range: Some((start, start + "TOKEN".len())),
        }];

        let combined = format_history_handoff([&previous], prompt, &mut attachments);
        let formatted = format_prompt_with_attachments(&combined, &attachments);
        assert!(formatted.contains("### User\nPrevious request"));
        assert!(formatted.ends_with("### User\nÄndere `src/main.rs` bitte"));
    }
}
