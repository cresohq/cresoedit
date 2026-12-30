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
        if attachments.is_empty() {
            prop_assert_eq!(formatted, prompt);
        } else {
            prop_assert!(formatted.contains("body"));
        }
    }

    #[test]
    fn recent_turns_fit_the_budget_and_keep_the_longest_newest_suffix(
        texts in prop::collection::vec(".{0,80}", 1..6),
        budget in 0usize..400,
    ) {
        let turns: Vec<(&'static str, &str)> = texts
            .iter()
            .enumerate()
            .map(|(i, text)| (if i % 2 == 0 { "User" } else { "Assistant" }, text.as_str()))
            .collect();
        let (selected, truncated) = select_recent_turns(&turns, budget);
        let cost = |role: &str, text: &str| role.len() + text.len() + 8;
        let used: usize = selected.iter().map(|&(role, text)| cost(role, text)).sum();
        prop_assert!(used <= budget);
        let Some(&(role, newest)) = turns.last() else {
            return Err(TestCaseError::fail("no turns"));
        };
        let max_len = budget.saturating_sub(role.len() + 8);
        if cost(role, newest) > budget {
            // The newest turn alone overflows: only its longest fitting suffix is kept.
            prop_assert!(truncated);
            prop_assert!(selected.len() <= 1);
            let kept = selected.last().map_or("", |&(_, text)| text);
            prop_assert!(newest.ends_with(kept));
            prop_assert!(kept.len() <= max_len);
            prop_assert!(kept.len() + 3 >= max_len);
        } else {
            prop_assert_eq!(selected.last().copied(), Some((role, newest)));
            prop_assert_eq!(truncated, selected.len() < turns.len());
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
        created_at_secs: None,
        provider: None,
        answer_start: None,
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

    let combined = format_history_handoff([&previous], prompt, &[], &mut attachments);
    let formatted = format_prompt_with_attachments(&combined, &attachments);
    assert!(formatted.contains("### User\nPrevious request"));
    assert!(formatted.ends_with("### User\nÄndere `src/main.rs` bitte"));
}

#[test]
fn keeps_a_leading_slash_command_first_and_appends_context() {
    let file = attachment("main.rs", "src/main.rs", None, None, None);
    assert_eq!(
        format_prompt_with_attachments("/review focus on errors", std::slice::from_ref(&file)),
        "/review focus on errors\n\nAttached workspace context:\n- src/main.rs"
    );
    for prompt in ["/ not a command", "//comment", "Run /review"] {
        assert!(
            format_prompt_with_attachments(prompt, std::slice::from_ref(&file))
                .starts_with("Attached workspace context:\n"),
            "{prompt}"
        );
    }
}

#[test]
fn handoff_keeps_the_end_of_a_newest_turn_larger_than_the_budget() {
    let marker = "FINAL-CONCLUSION-MARKER";
    let answer = format!("{}{marker}", "a".repeat(60_000));
    let messages = [
        chat_message(1, ChatMessageRole::User, "Write a long report"),
        chat_message(2, ChatMessageRole::Assistant, &answer),
    ];
    let wire = format_account_switch_handoff(&messages, "continue");
    assert!(wire.contains(&format!("{marker}\n\n--- end prior conversation ---")));
    assert!(wire.contains("omitted to fit"));
    assert!(!wire.contains("Write a long report"));
    let overhead = "Assistant".len() + 8;
    assert!(wire.len() > ACCOUNT_SWITCH_HANDOFF_BUDGET - overhead);
    assert!(wire.len() < ACCOUNT_SWITCH_HANDOFF_BUDGET + 1_000);
}

#[test]
fn oversized_newest_turn_is_cut_on_a_char_boundary() {
    let text = "ä".repeat(30);
    let turns = [("User", text.as_str())];
    // 4 + 8 bytes of overhead leaves 15 bytes: the suffix must start on a boundary.
    let (selected, truncated) = select_recent_turns(&turns, 27);
    assert!(truncated);
    assert_eq!(selected, vec![("User", "ä".repeat(7).as_str())]);
}
