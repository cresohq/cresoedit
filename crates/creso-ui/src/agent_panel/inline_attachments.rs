//! Pure helpers for inline composer attachment tokens and sent-message inline layout.

use std::collections::HashMap;
use std::ops::Range;
use std::path::PathBuf;

use creso_agents::ContextAttachment;
use gpui_kit::component::input::{InlineToken, InputContent};

/// Clipboard text longer than this many lines is attached as an inline chip instead of raw lines.
pub(super) const LARGE_PASTE_LINE_THRESHOLD: usize = 40;

pub(super) fn normalize_newlines(text: &str) -> String {
    text.replace("\r\n", "\n")
}

/// `⌘V` attaches editor snippets/images/large pastes; holding Shift (`⌘⇧V`) inserts plain text.
pub(super) const fn prefers_plain_text_paste(shift_held: bool) -> bool {
    shift_held
}

/// Builds a context chip for a long clipboard paste, or `None` when it should stay raw text.
pub(super) fn large_paste_attachment(text: &str) -> Option<ContextAttachment> {
    let normalized = normalize_newlines(text);
    if normalized.trim().is_empty() {
        return None;
    }
    let line_count = count_text_lines(&normalized);
    if line_count <= LARGE_PASTE_LINE_THRESHOLD {
        return None;
    }
    let name = pasted_text_attachment_name(&normalized);
    Some(ContextAttachment {
        label: format!("{name} ({line_count} lines)"),
        path: PathBuf::from(format!("clipboard/{name}.txt")),
        line_range: Some((1, line_count)),
        snippet: Some(normalized),
        image: None,
        prompt_skill: false,
        inline_range: None,
    })
}

fn count_text_lines(text: &str) -> usize {
    if text.is_empty() {
        return 0;
    }
    text.lines().count().max(1)
}

/// Derives a short chip/file stem from the first word of the pasted text.
fn pasted_text_attachment_name(text: &str) -> String {
    let first_token = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .and_then(|line| line.split_whitespace().next())
        .unwrap_or("paste");
    let mut name: String = first_token
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || *ch == '-' || *ch == '_')
        .take(32)
        .collect();
    if name.is_empty() {
        name = String::from("paste");
    }
    // Lowercase keeps chip labels predictable next to file-path attachments.
    name.make_ascii_lowercase();
    name
}

/// A block inside a rendered user chat message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum MessageBlock<'a> {
    /// One or more consecutive lines without inline chips, rendered as standard Markdown.
    Markdown(&'a str),
    /// A single line containing one or more inline attachment chips interleaved with text.
    InlineLine(Vec<MessageInlinePart<'a>>),
}

/// An inline segment inside [`MessageBlock::InlineLine`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum MessageInlinePart<'a> {
    Text(&'a str),
    Chip(&'a ContextAttachment),
}

/// Generates the next unique inline token identifier.
pub(super) fn next_inline_token_id(seq: &mut u64) -> String {
    *seq = seq.saturating_add(1);
    format!("att-{seq}")
}

/// Builds a sanitized `InlineToken` for a composer attachment.
pub(super) fn inline_token_for_attachment(token_id: &str, chip: &ContextAttachment) -> InlineToken {
    let sanitized = sanitize_token_label(&chip.label);
    let display = if sanitized.starts_with('@') {
        sanitized
    } else {
        format!("@{sanitized}")
    };
    InlineToken::new(token_id.to_owned(), display.clone()).with_label(display)
}

/// Determines whether inserting an inline token at `selection` needs a leading or trailing space.
pub(super) fn inline_insert_padding(text: &str, selection: Range<usize>) -> (bool, bool) {
    let start = selection.start.min(selection.end).min(text.len());
    let end = selection.start.max(selection.end).min(text.len());
    let lead_space = text
        .get(..start)
        .and_then(|before| before.chars().next_back())
        .is_some_and(|ch| !ch.is_whitespace());
    let trail_space = text
        .get(end..)
        .and_then(|after| after.chars().next())
        .is_none_or(|ch| !ch.is_whitespace());
    (lead_space, trail_space)
}

/// Extracts the trimmed prompt text and ordered attachment list (inline + header) from composer state.
pub(super) fn extract_prompt_with_inline_attachments(
    content: &InputContent,
    registry: &HashMap<String, ContextAttachment>,
    header_attachments: &[ContextAttachment],
) -> (String, Vec<ContextAttachment>) {
    let raw = content.text().as_ref();
    let trim_start_slice = raw.trim_start();
    let leading_trim = raw.len().saturating_sub(trim_start_slice.len());
    let trimmed = trim_start_slice.trim_end();

    let mut attachments = Vec::with_capacity(content.tokens().len() + header_attachments.len());
    for span in content.tokens() {
        let Some(base) = registry.get(span.token().id().as_ref()) else {
            continue;
        };
        let range = span.range();
        if let (Some(start), Some(end)) = (
            range.start.checked_sub(leading_trim),
            range.end.checked_sub(leading_trim),
        ) && start < end
            && end <= trimmed.len()
            && trimmed.is_char_boundary(start)
            && trimmed.is_char_boundary(end)
        {
            let mut att = base.clone();
            att.inline_range = Some((start, end));
            attachments.push(att);
        }
    }

    for header in header_attachments {
        let mut att = header.clone();
        att.inline_range = None;
        attachments.push(att);
    }

    (trimmed.to_owned(), attachments)
}

/// Rebuilds an `InputContent`, inline lookup map, and header attachment list from stored message data.
pub(super) fn build_input_content_from_attachments(
    text: &str,
    attachments: &[ContextAttachment],
    next_seq: &mut u64,
) -> (
    InputContent,
    HashMap<String, ContextAttachment>,
    Vec<ContextAttachment>,
) {
    let (header_refs, inline_spans) = partition_attachments(text, attachments);
    let mut header_attachments: Vec<ContextAttachment> = header_refs
        .into_iter()
        .map(|att| {
            let mut cloned = att.clone();
            cloned.inline_range = None;
            cloned
        })
        .collect();

    let mut content = InputContent::new(text.to_owned());
    let mut registry = HashMap::with_capacity(inline_spans.len());

    for (start, end, att) in inline_spans {
        let Some(slice) = text.get(start..end) else {
            let mut fallback = att.clone();
            fallback.inline_range = None;
            header_attachments.push(fallback);
            continue;
        };
        let token_id = next_inline_token_id(next_seq);
        let token =
            InlineToken::new(token_id.clone(), slice.to_owned()).with_label(slice.to_owned());
        if let Ok(updated) = content.clone().with_token(start..end, token) {
            content = updated;
            let mut stored = att.clone();
            stored.inline_range = None;
            registry.insert(token_id, stored);
        } else {
            let mut fallback = att.clone();
            fallback.inline_range = None;
            header_attachments.push(fallback);
        }
    }

    (content, registry, header_attachments)
}

/// Preserves existing inline tokens when dictation appends text to `prefix`.
pub(super) fn with_preserved_tokens(prefix: &InputContent, combined: String) -> InputContent {
    let mut content = InputContent::new(combined);
    for span in prefix.tokens() {
        if let Ok(updated) = content
            .clone()
            .with_token(span.range(), span.token().clone())
        {
            content = updated;
        }
    }
    content
}

/// Splits a sent chat message into header chips and ordered body blocks with inline chips in place.
pub(super) fn layout_message_with_inline_attachments<'a>(
    text: &'a str,
    chips: &'a [ContextAttachment],
) -> (Vec<&'a ContextAttachment>, Vec<MessageBlock<'a>>) {
    let (header_chips, inline_spans) = partition_attachments(text, chips);
    if inline_spans.is_empty() {
        let blocks = if text.is_empty() {
            Vec::new()
        } else {
            vec![MessageBlock::Markdown(text)]
        };
        return (header_chips, blocks);
    }

    let mut blocks: Vec<MessageBlock<'a>> = Vec::new();
    let mut md_start: Option<usize> = None;
    let mut md_end: usize = 0;
    let mut line_start: usize = 0;
    let mut chip_idx: usize = 0;

    for raw_line in text.split('\n') {
        let line_end = line_start + raw_line.len();
        let line_has_chip = inline_spans
            .get(chip_idx)
            .is_some_and(|&(start, end, _)| start >= line_start && end <= line_end);

        if line_has_chip {
            if let Some(start) = md_start.take()
                && let Some(md) = text.get(start..md_end)
                && !md.is_empty()
            {
                blocks.push(MessageBlock::Markdown(md));
            }

            let mut parts = Vec::new();
            let mut cursor = line_start;
            while let Some(&(start, end, chip)) = inline_spans.get(chip_idx) {
                if start < line_start || end > line_end {
                    break;
                }
                if let Some(before) = text.get(cursor..start) {
                    push_inline_text_part(&mut parts, before, cursor > line_start, true);
                }
                parts.push(MessageInlinePart::Chip(chip));
                cursor = end;
                chip_idx += 1;
            }
            if let Some(after) = text.get(cursor..line_end) {
                push_inline_text_part(&mut parts, after, true, false);
            }
            if !parts.is_empty() {
                blocks.push(MessageBlock::InlineLine(parts));
            }
        } else {
            if md_start.is_none() {
                md_start = Some(line_start);
            }
            md_end = line_end;
        }

        line_start = (line_end + 1).min(text.len());
    }

    if let Some(start) = md_start
        && let Some(md) = text.get(start..md_end)
        && !md.is_empty()
    {
        blocks.push(MessageBlock::Markdown(md));
    }

    (header_chips, blocks)
}

fn push_inline_text_part<'a>(
    parts: &mut Vec<MessageInlinePart<'a>>,
    raw: &'a str,
    trim_left: bool,
    trim_right: bool,
) {
    let mut slice = raw;
    if trim_left {
        slice = slice.trim_start_matches([' ', '\t']);
    }
    if trim_right {
        slice = slice.trim_end_matches([' ', '\t']);
    }
    if !slice.is_empty() {
        parts.push(MessageInlinePart::Text(slice));
    }
}

fn partition_attachments<'a>(
    text: &str,
    attachments: &'a [ContextAttachment],
) -> (
    Vec<&'a ContextAttachment>,
    Vec<(usize, usize, &'a ContextAttachment)>,
) {
    let mut headers = Vec::new();
    let mut candidates = Vec::new();

    for att in attachments {
        if att.image.is_none()
            && let Some((start, end)) = att.inline_range
            && start < end
            && end <= text.len()
            && text.is_char_boundary(start)
            && text.is_char_boundary(end)
            && text
                .get(start..end)
                .is_some_and(|slice| !slice.contains(['\n', '\r']))
        {
            candidates.push((start, end, att));
        } else {
            headers.push(att);
        }
    }

    candidates.sort_by_key(|&(start, end, _)| (start, end));

    let mut inline_spans = Vec::with_capacity(candidates.len());
    let mut last_end = 0_usize;
    for (start, end, att) in candidates {
        if start >= last_end {
            inline_spans.push((start, end, att));
            last_end = end;
        } else {
            headers.push(att);
        }
    }

    (headers, inline_spans)
}

fn sanitize_token_label(label: &str) -> String {
    let cleaned: String = label
        .chars()
        .map(|ch| {
            if ch.is_control() || matches!(ch, '\u{2028}' | '\u{2029}') {
                ' '
            } else {
                ch
            }
        })
        .collect();
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        String::from("attachment")
    } else {
        collapsed
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use gpui_kit::component::input::InlineTokenSpan;

    use super::*;

    fn sample_chip(label: &str, path: &str, snippet: Option<&str>) -> ContextAttachment {
        ContextAttachment {
            label: label.to_owned(),
            path: PathBuf::from(path),
            line_range: None,
            snippet: snippet.map(ToOwned::to_owned),
            image: None,
            prompt_skill: false,
            inline_range: None,
        }
    }

    #[test]
    fn computes_smart_spacing_around_inserted_tokens() {
        assert_eq!(inline_insert_padding("", 0..0), (false, true));
        assert_eq!(inline_insert_padding("Fehler:", 7..7), (true, true));
        assert_eq!(inline_insert_padding("Fehler: ", 8..8), (false, true));
        assert_eq!(inline_insert_padding("Fehler:\n", 8..8), (false, true));
        assert_eq!(inline_insert_padding("hello world", 5..5), (true, false));
        assert_eq!(inline_insert_padding("hello world", 6..6), (false, true));
        assert_eq!(inline_insert_padding("hello", 2..5), (true, true));
    }

    #[test]
    fn sanitizes_control_chars_from_inline_token_labels() {
        let chip = sample_chip("err\nor\t(50\u{2028}lines)", "clipboard/err.txt", None);
        let token = inline_token_for_attachment("att-1", &chip);
        assert_eq!(token.id().as_ref(), "att-1");
        assert_eq!(token.text().as_ref(), "@err or (50 lines)");
        assert_eq!(token.label().as_ref(), "@err or (50 lines)");

        let empty = sample_chip(" \n\t ", "clipboard/empty.txt", None);
        let fallback = inline_token_for_attachment("att-2", &empty);
        assert_eq!(fallback.text().as_ref(), "@attachment");
    }

    #[test]
    fn extracts_shifted_inline_ranges_after_trimming_and_roundtrips_to_input_content()
    -> Result<(), Box<dyn std::error::Error>> {
        let chip1 = sample_chip("error (50 lines)", "clipboard/error.txt", Some("boom"));
        let chip2 = sample_chip("cargo (45 lines)", "clipboard/cargo.txt", Some("[package]"));
        let tok1 = inline_token_for_attachment("att-1", &chip1);
        let tok2 = inline_token_for_attachment("att-2", &chip2);

        let raw = format!("  Erst {} dann {} ende  ", tok1.text(), tok2.text());
        let start1 = raw.find(tok1.text().as_ref()).ok_or("missing tok1")?;
        let end1 = start1 + tok1.text().len();
        let start2 = raw.find(tok2.text().as_ref()).ok_or("missing tok2")?;
        let end2 = start2 + tok2.text().len();

        let content = InputContent::new(raw)
            .with_token(start1..end1, tok1)?
            .with_token(start2..end2, tok2)?;
        let registry = HashMap::from([
            (String::from("att-1"), chip1),
            (String::from("att-2"), chip2),
        ]);

        let (prompt, attachments) =
            extract_prompt_with_inline_attachments(&content, &registry, &[]);
        assert_eq!(prompt, "Erst @error (50 lines) dann @cargo (45 lines) ende");
        assert_eq!(attachments.len(), 2);

        let first = attachments.first().ok_or("missing first")?;
        let second = attachments.get(1).ok_or("missing second")?;
        assert_eq!(
            first.inline_range.and_then(|(s, e)| prompt.get(s..e)),
            Some("@error (50 lines)")
        );
        assert_eq!(
            second.inline_range.and_then(|(s, e)| prompt.get(s..e)),
            Some("@cargo (45 lines)")
        );

        let mut seq = 10;
        let (rebuilt, rebuilt_reg, headers) =
            build_input_content_from_attachments(&prompt, &attachments, &mut seq);
        assert_eq!(headers, Vec::new());
        assert_eq!(rebuilt.text().as_ref(), prompt);
        assert_eq!(rebuilt.tokens().len(), 2);
        assert_eq!(rebuilt_reg.len(), 2);
        Ok(())
    }

    #[test]
    fn preserves_inline_tokens_when_dictation_appends_text()
    -> Result<(), Box<dyn std::error::Error>> {
        let chip = sample_chip("error (50 lines)", "clipboard/error.txt", Some("boom"));
        let token = inline_token_for_attachment("att-1", &chip);
        let prefix_text = format!("Sieh dir {} an", token.text());
        let start = "Sieh dir ".len();
        let end = start + token.text().len();
        let prefix = InputContent::new(prefix_text).with_token(start..end, token)?;

        let combined = format!("{} und sag Bescheid", prefix.text());
        let updated = with_preserved_tokens(&prefix, combined);
        assert_eq!(updated.tokens().len(), 1);
        assert_eq!(
            updated.tokens().first().map(InlineTokenSpan::range),
            Some(start..end)
        );
        Ok(())
    }

    #[test]
    fn lays_out_mixed_markdown_and_inline_chip_lines_in_order() -> Result<(), &'static str> {
        let text = "Intro line\nSecond line\nFehler: @error (50 lines) und @cfg (42 lines)!\nOutro";
        let err_start = text.find("@error (50 lines)").ok_or("missing err")?;
        let err_end = err_start + "@error (50 lines)".len();
        let cfg_start = text.find("@cfg (42 lines)").ok_or("missing cfg")?;
        let cfg_end = cfg_start + "@cfg (42 lines)".len();

        let mut c1 = sample_chip("error (50 lines)", "clipboard/error.txt", Some("e"));
        c1.inline_range = Some((err_start, err_end));
        let mut c2 = sample_chip("cfg (42 lines)", "clipboard/cfg.txt", Some("c"));
        c2.inline_range = Some((cfg_start, cfg_end));
        let header = sample_chip("legacy.rs", "src/legacy.rs", None);

        let chips = vec![c1, c2, header];
        let (headers, blocks) = layout_message_with_inline_attachments(text, &chips);
        assert_eq!(headers.len(), 1);
        assert_eq!(headers.first().map(|c| c.label.as_str()), Some("legacy.rs"));
        assert_eq!(blocks.len(), 3);
        assert_eq!(
            blocks.first(),
            Some(&MessageBlock::Markdown("Intro line\nSecond line"))
        );
        assert_eq!(
            blocks.get(1),
            Some(&MessageBlock::InlineLine(vec![
                MessageInlinePart::Text("Fehler:"),
                MessageInlinePart::Chip(chips.first().ok_or("missing c1")?),
                MessageInlinePart::Text("und"),
                MessageInlinePart::Chip(chips.get(1).ok_or("missing c2")?),
                MessageInlinePart::Text("!"),
            ]))
        );
        assert_eq!(blocks.get(2), Some(&MessageBlock::Markdown("Outro")));
        Ok(())
    }

    #[test]
    fn normalizes_clipboard_line_endings_for_snippet_matching() {
        assert_eq!(normalize_newlines("first\r\nsecond"), "first\nsecond");
    }

    #[test]
    fn shift_paste_prefers_plain_text_over_context_attachment() {
        assert!(!prefers_plain_text_paste(false));
        assert!(prefers_plain_text_paste(true));
    }

    #[test]
    fn names_large_pastes_from_the_first_word_and_keeps_short_pastes_inline()
    -> Result<(), &'static str> {
        use std::fmt::Write as _;

        let short = (1..=LARGE_PASTE_LINE_THRESHOLD)
            .map(|n| format!("line-{n}"))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(large_paste_attachment(&short).is_none());

        let mut long = String::from("  Error: boom\n");
        for n in 2..=41 {
            writeln!(long, "stack frame {n}").map_err(|_| "write failed")?;
        }
        let chip = large_paste_attachment(&long).ok_or("long paste should become an attachment")?;
        assert_eq!(chip.label, "error (41 lines)");
        assert_eq!(chip.path, PathBuf::from("clipboard/error.txt"));
        assert_eq!(chip.line_range, Some((1, 41)));
        assert_eq!(chip.snippet.as_deref(), Some(long.as_str()));
        Ok(())
    }

    #[test]
    fn falls_back_to_paste_when_first_token_has_no_safe_chars() {
        assert_eq!(pasted_text_attachment_name("!!!\nbody"), "paste");
        assert_eq!(pasted_text_attachment_name("FooBar_1 baz"), "foobar_1");
        assert_eq!(count_text_lines(""), 0);
        assert_eq!(count_text_lines("one"), 1);
        assert_eq!(count_text_lines("one\ntwo\n"), 2);
    }
}
