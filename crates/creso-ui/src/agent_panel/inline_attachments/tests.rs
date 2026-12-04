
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

    let (prompt, attachments) = extract_prompt_with_inline_attachments(&content, &registry, &[]);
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
fn preserves_inline_tokens_when_dictation_appends_text() -> Result<(), Box<dyn std::error::Error>> {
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
fn names_large_pastes_from_the_first_word_and_keeps_short_pastes_inline() -> Result<(), &'static str>
{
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
