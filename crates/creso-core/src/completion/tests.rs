
use super::{
    CompletionDismissAction, CompletionDismissState, MAX_BUFFER_COMPLETIONS, identifier_prefix,
    iter_words, suggest_buffer_words,
};

#[test]
fn identifier_prefix_reads_word_before_cursor() {
    assert_eq!(identifier_prefix("hello world", 5), "hello");
    assert_eq!(identifier_prefix("hello world", 6), "");
    assert_eq!(identifier_prefix("hello world", 8), "wo");
    assert_eq!(identifier_prefix("fn foo_bar(", 10), "foo_bar");
    assert_eq!(identifier_prefix("", 0), "");
    assert_eq!(identifier_prefix("abc", 99), "abc");
}

#[test]
fn identifier_prefix_handles_unicode() {
    let text = "let αβγ = 1";
    let offset = text.find('=').unwrap_or(text.len());
    assert_eq!(identifier_prefix(text, offset - 1), "αβγ");
}

#[test]
fn iter_words_skips_short_tokens() {
    let words: Vec<&str> = iter_words("a ab abc _x _xy").collect();
    assert_eq!(words, vec!["ab", "abc", "_x", "_xy"]);
}

#[test]
fn suggest_ranks_case_sensitive_before_insensitive() {
    let text = "Apple apple Application apply";
    let hits = suggest_buffer_words(&[text], "App", MAX_BUFFER_COMPLETIONS);
    assert_eq!(
        hits,
        vec![
            String::from("Apple"),
            String::from("Application"),
            String::from("apple"),
            String::from("apply"),
        ]
    );
}

#[test]
fn suggest_excludes_exact_prefix_and_respects_limit() {
    let text = "foo foobar foobaz food";
    let hits = suggest_buffer_words(&[text], "foo", 2);
    assert_eq!(hits, vec![String::from("food"), String::from("foobar")]);
}

#[test]
fn suggest_merges_multiple_sources_deduped() {
    let hits = suggest_buffer_words(&["alpha alpine", "alpha altar"], "al", 10);
    assert_eq!(
        hits,
        vec![
            String::from("alpha"),
            String::from("altar"),
            String::from("alpine"),
        ]
    );
}

#[test]
fn dismiss_suppresses_until_caret_moves() {
    let mut state = CompletionDismissState::default();
    assert_eq!(state.note(true, 4, 10), CompletionDismissAction::None);
    assert_eq!(state.note(false, 4, 10), CompletionDismissAction::None);
    assert!(state.suppresses_auto_at(4));
    assert_eq!(state.note(true, 4, 10), CompletionDismissAction::ForceClose);
    assert_eq!(state.note(false, 4, 10), CompletionDismissAction::None);
    assert!(state.suppresses_auto_at(4));

    assert_eq!(state.note(false, 5, 10), CompletionDismissAction::None);
    assert!(!state.suppresses_auto_at(4));
    assert!(!state.suppresses_auto_at(5));
}

#[test]
fn accept_edit_does_not_suppress() {
    let mut state = CompletionDismissState::default();
    assert_eq!(state.note(true, 4, 10), CompletionDismissAction::None);
    // Enter accepts: caret and text both change as the menu closes.
    assert_eq!(state.note(false, 8, 14), CompletionDismissAction::None);
    assert!(!state.suppresses_auto_at(4));
    assert!(!state.suppresses_auto_at(8));
}

#[test]
fn clear_allows_auto_again_at_same_caret() {
    let mut state = CompletionDismissState::default();
    state.note(true, 3, 6);
    state.note(false, 3, 6);
    assert!(state.suppresses_auto_at(3));
    state.clear();
    assert!(!state.suppresses_auto_at(3));
    assert_eq!(state.note(true, 3, 6), CompletionDismissAction::None);
}

#[test]
fn mark_dismissed_blocks_immediate_reopen() {
    let mut state = CompletionDismissState::default();
    state.note(true, 2, 5);
    state.mark_dismissed_at(2, 5);
    assert!(state.suppresses_auto_at(2));
    assert_eq!(state.note(true, 2, 5), CompletionDismissAction::ForceClose);
}
