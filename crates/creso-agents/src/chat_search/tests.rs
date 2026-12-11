use proptest::prelude::*;

use super::*;

fn query(input: &str) -> Result<ChatSearchQuery, String> {
    ChatSearchQuery::parse(input).ok_or_else(|| format!("no words in {input:?}"))
}

fn marked<'a>(text: &'a str, ranges: &[Range<usize>]) -> Vec<&'a str> {
    ranges
        .iter()
        .filter_map(|range| text.get(range.clone()))
        .collect()
}

#[test]
fn empty_queries_have_no_words() {
    assert_eq!(ChatSearchQuery::parse(""), None);
    assert_eq!(ChatSearchQuery::parse(" \t\n "), None);
}

#[test]
fn matching_ignores_case() -> Result<(), String> {
    let text = "Fix the Parser crash";
    let found = query("parser CRASH")?.find(text).ok_or("no match")?;
    assert_eq!(marked(text, &found), ["Parser", "crash"]);
    Ok(())
}

#[test]
fn every_word_must_occur() -> Result<(), String> {
    assert_eq!(query("parser lexer")?.find("Fix the parser"), None);
    Ok(())
}

#[test]
fn finds_matches_at_the_start_and_end() -> Result<(), String> {
    let text = "cache the rope cache";
    let found = query("cache")?.find(text).ok_or("no match")?;
    assert_eq!(found, [0..5, 15..20]);
    Ok(())
}

#[test]
fn finds_several_matches_in_one_message_and_merges_overlaps() -> Result<(), String> {
    let text = "undo, redo, undo again";
    let found = query("undo do")?.find(text).ok_or("no match")?;
    assert_eq!(marked(text, &found), ["undo", "do", "undo"]);
    Ok(())
}

#[test]
fn matches_non_ascii_text_on_character_boundaries() -> Result<(), String> {
    let text = "Die ÄPFEL und die Straße 🍎 Äpfel";
    let found = query("äpfel straße")?.find(text).ok_or("no match")?;
    assert_eq!(marked(text, &found), ["ÄPFEL", "Straße", "Äpfel"]);
    Ok(())
}

#[test]
fn maps_lowercase_expansions_back_to_whole_characters() -> Result<(), String> {
    // `İ` lowercases to two characters (`i` and a combining dot).
    let text = "İstanbul and istanbul";
    let found = query("stanbul")?.find(text).ok_or("no match")?;
    assert_eq!(marked(text, &found), ["stanbul", "stanbul"]);
    let found = query("i̇stanbul")?.find(text).ok_or("no match")?;
    assert_eq!(marked(text, &found), ["İstanbul"]);
    Ok(())
}

#[test]
fn a_word_ending_in_sigma_matches_in_any_case() -> Result<(), String> {
    // `str::to_lowercase` turns a word-final `Σ` into `ς`, `char::to_lowercase` into `σ`.
    let text = "ΟΔΟΣ, οδος, Οδός";
    let found = query("ΟΔΟΣ")?.find(text).ok_or("no match")?;
    assert_eq!(marked(text, &found), ["ΟΔΟΣ", "οδος"]);
    let found = query("οδός")?.find(text).ok_or("no match")?;
    assert_eq!(marked(text, &found), ["Οδός"]);
    let found = query("σ")?.find(text).ok_or("no match")?;
    assert_eq!(marked(text, &found), ["Σ", "ς", "ς"]);
    Ok(())
}

#[test]
fn a_non_ascii_word_never_matches_ascii_text() -> Result<(), String> {
    assert_eq!(query("straße")?.find("strasse"), None);
    Ok(())
}

#[test]
fn short_texts_are_kept_whole_with_marks() -> Result<(), String> {
    let text = "Rename the parser";
    let found = query("parser")?.find(text).ok_or("no match")?;
    let snippet = snippet(text, &found, SNIPPET_CHARS);
    assert_eq!(snippet.text, "Rename the parser");
    assert_eq!(marked(&snippet.text, &snippet.marks), ["parser"]);
    Ok(())
}

#[test]
fn long_texts_are_cut_around_the_first_match() -> Result<(), String> {
    let text = format!("{} needle {}", "a ".repeat(100), "b ".repeat(100));
    let found = query("needle")?.find(&text).ok_or("no match")?;
    let snippet = snippet(&text, &found, 60);
    assert!(snippet.text.starts_with('…'));
    assert!(snippet.text.ends_with('…'));
    assert_eq!(snippet.text.chars().count(), 62);
    assert_eq!(marked(&snippet.text, &snippet.marks), ["needle"]);
    Ok(())
}

#[test]
fn a_match_at_the_very_end_stays_in_the_snippet() -> Result<(), String> {
    let text = format!("{}needle", "x".repeat(300));
    let found = query("needle")?.find(&text).ok_or("no match")?;
    let snippet = snippet(&text, &found, SNIPPET_CHARS);
    assert!(snippet.text.starts_with('…'));
    assert!(snippet.text.ends_with("needle"));
    assert_eq!(marked(&snippet.text, &snippet.marks), ["needle"]);
    Ok(())
}

#[test]
fn snippets_collapse_whitespace_and_line_breaks() -> Result<(), String> {
    let text = "  first line\n\n\tsecond   line  ";
    let found = query("second")?.find(text).ok_or("no match")?;
    let snippet = snippet(text, &found, SNIPPET_CHARS);
    assert_eq!(snippet.text, "first line second line");
    assert_eq!(marked(&snippet.text, &snippet.marks), ["second"]);
    Ok(())
}

#[test]
fn snippets_mark_every_match_they_show() -> Result<(), String> {
    let text = "Ünïcode: ÜNÏCODE and ünïcode 🦀";
    let found = query("ünïcode")?.find(text).ok_or("no match")?;
    let snippet = snippet(text, &found, SNIPPET_CHARS);
    assert_eq!(
        marked(&snippet.text, &snippet.marks),
        ["Ünïcode", "ÜNÏCODE", "ünïcode"]
    );
    Ok(())
}

#[test]
fn searches_prompts_and_replies_but_not_system_notices() -> Result<(), String> {
    let messages = [
        (ChatMessageRole::System, "needle in a notice"),
        (ChatMessageRole::User, "nothing here"),
        (ChatMessageRole::Assistant, "found the needle"),
        (ChatMessageRole::User, "another needle"),
    ];
    let found = search_chat(&query("needle")?, "#1", messages).ok_or("no match")?;
    assert_eq!(found.message_index, Some(2));
    assert_eq!(found.matching_messages, 2);
    assert_eq!(found.snippet.text, "found the needle");
    Ok(())
}

#[test]
fn a_title_match_without_message_match_points_at_no_message() -> Result<(), String> {
    let messages = [(ChatMessageRole::User, "hello")];
    let found = search_chat(&query("parser")?, "Parser rewrite", messages).ok_or("no match")?;
    assert_eq!(found.message_index, None);
    assert_eq!(
        marked(&found.snippet.text, &found.snippet.marks),
        ["Parser"]
    );
    assert_eq!(
        search_chat(&query("lexer")?, "Parser rewrite", messages),
        None
    );
    Ok(())
}

proptest! {
    #[test]
    fn matches_and_marks_lie_on_character_boundaries(
        text in "[a-zA-ZäÄßİ🦀 \n]{0,200}",
        word in "[a-zäßİ]{1,3}",
    ) {
        let Some(query) = ChatSearchQuery::parse(&word) else {
            return Ok(());
        };
        if let Some(found) = query.find(&text) {
            for range in &found {
                prop_assert!(text.get(range.clone()).is_some());
            }
            let snippet = snippet(&text, &found, 40);
            prop_assert!(snippet.text.chars().count() <= 42);
            for mark in &snippet.marks {
                prop_assert!(!mark.is_empty());
                prop_assert!(snippet.text.get(mark.clone()).is_some());
            }
        }
    }
}
