use super::{HANDOFF_CHANGED_FILES_LIMIT, HandoffFileChange, format_changed_files_section};
use crate::prompt_format::format_history_handoff;
use crate::{ChatMessage, ChatMessageRole};

fn file(path: &str, sources: &[&str], unknown: bool) -> HandoffFileChange {
    HandoffFileChange {
        path: path.into(),
        lines_added: 3,
        lines_removed: 1,
        lines_incomplete: false,
        sources: sources.iter().map(|s| (*s).to_owned()).collect(),
        unknown_source: unknown,
    }
}

fn message(text: &str) -> ChatMessage {
    ChatMessage {
        id: 1,
        role: ChatMessageRole::User,
        text: text.into(),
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
fn an_empty_list_leaves_the_handoff_unchanged() {
    assert_eq!(format_changed_files_section(&[]), None);
    let previous = message("Earlier request");
    let without = format_history_handoff([&previous], "continue", &[], &mut []);
    assert!(!without.contains("Files already changed"));
    assert!(without.ends_with("--- end prior conversation ---\n\n### User\ncontinue"));
}

#[test]
fn lists_turns_unknown_sources_and_shared_owners_once() {
    let files = [
        file("src/a.rs", &["turn 1 (\"Fix it\")"], false),
        file("build.log", &[], true),
        file("src/shared.rs", &["turn 2 (\"Go\")", "another chat"], false),
        file("src/mixed.rs", &["turn 3 (\"x\ny\")"], true),
    ];
    let section = format_changed_files_section(&files).unwrap_or_default();
    assert!(section.starts_with("--- Files already changed in this chat ---\n"));
    assert!(section.contains("`git diff`"));
    assert!(section.contains("- src/a.rs (+3/-1): turn 1 (\"Fix it\")\n"));
    assert!(section.contains("- build.log (+3/-1): unknown source\n"));
    assert!(section.contains("- src/shared.rs (+3/-1): turn 2 (\"Go\"), another chat\n"));
    assert!(section.contains("- src/mixed.rs (+3/-1): turn 3 (\"x y\"), unknown source\n"));
    assert_eq!(section.matches("src/shared.rs").count(), 1);
    assert!(!section.contains("more"));
}

#[test]
fn says_when_changes_are_missing_from_the_counts() {
    let mut partial = file("src/a.rs", &["turn 1"], false);
    partial.lines_incomplete = true;
    let section = format_changed_files_section(&[partial]).unwrap_or_default();
    assert!(section.contains("- src/a.rs (+3/-1, some changes not counted): turn 1\n"));
}

#[test]
fn caps_the_list_and_counts_the_rest() {
    let files: Vec<HandoffFileChange> = (0..HANDOFF_CHANGED_FILES_LIMIT + 7)
        .map(|i| file(&format!("f{i:03}.rs"), &["turn 1"], false))
        .collect();
    let section = format_changed_files_section(&files).unwrap_or_default();
    assert_eq!(
        section.matches("\n- f").count(),
        HANDOFF_CHANGED_FILES_LIMIT
    );
    assert!(section.contains("- f049.rs"));
    assert!(!section.contains("- f050.rs"));
    assert!(section.contains("…and 7 more\n"));

    let exact = files.get(..HANDOFF_CHANGED_FILES_LIMIT).unwrap_or_default();
    let section = format_changed_files_section(exact).unwrap_or_default();
    assert!(!section.contains("more"));
}

#[test]
fn the_handoff_puts_the_section_before_the_new_prompt() {
    let previous = message("Earlier request");
    let files = [file("src/a.rs", &["turn 1"], false)];
    let wire = format_history_handoff([&previous], "continue", &files, &mut []);
    let conversation_end = wire
        .find("--- end prior conversation ---")
        .unwrap_or(usize::MAX);
    let section = wire.find("--- Files already changed").unwrap_or(0);
    assert!(conversation_end < section);
    assert!(wire.ends_with("--- end files already changed ---\n\n### User\ncontinue"));
}
