use super::{MAX_SPEAK_CHARS, prepare_speakable_text};

fn speak(text: &str) -> String {
    prepare_speakable_text(text)
}

#[test]
fn plain_sentences_stay_as_they_are() {
    assert_eq!(
        speak("Hello world. How are you?"),
        "Hello world. How are you?"
    );
    assert_eq!(
        speak("Heute scheint die Sonne, aber morgen soll es regnen."),
        "Heute scheint die Sonne, aber morgen soll es regnen."
    );
}

#[test]
fn empty_and_symbol_only_input_gives_nothing() {
    assert_eq!(speak(""), "");
    assert_eq!(speak("   \n\n"), "");
    assert_eq!(speak("---\n| a | b |\n|---|---|"), "");
}

#[test]
fn fenced_code_blocks_are_left_out() {
    let raw = "Before.\n```rust\nfn main() {}\n```\nAfter.\n~~~\nlet x = 1;\n~~~\nEnd.";
    assert_eq!(speak(raw), "Before. After. End.");
}

#[test]
fn unclosed_fence_drops_the_rest() {
    assert_eq!(speak("Intro.\n```\ncode\nmore code"), "Intro.");
}

#[test]
fn inline_code_keeps_plain_words_only() {
    assert_eq!(speak("Run `cargo` now."), "Run cargo now.");
    assert_eq!(
        speak("Call `synthesize_text(id, text)` first."),
        "Call first."
    );
    assert_eq!(speak("Use ``a `b` c`` here."), "Use here.");
    assert_eq!(speak("A stray ` tick."), "A stray tick.");
}

#[test]
fn file_paths_are_left_out() {
    assert_eq!(
        speak("I changed crates/creso-speech/src/synthesize.rs and Cargo.toml."),
        "I changed and."
    );
    assert_eq!(speak("See ~/.config/cresoedit for it."), "See for it.");
    assert_eq!(speak("Open /usr/local/bin today."), "Open today.");
    assert_eq!(speak("Edit src/main.rs, then build."), "Edit, then build.");
}

#[test]
fn slashes_between_words_and_abbreviations_stay() {
    assert_eq!(speak("Input/output works."), "Input output works.");
    assert_eq!(speak("Das ist z.B. gut."), "Das ist z.B. gut.");
    assert_eq!(speak("Use it, e.g. here."), "Use it, e.g. here.");
    assert_eq!(speak("Version 2.3 is out."), "Version 2.3 is out.");
    assert_eq!(speak("Open 24/7 at 50 km/h."), "Open 24 7 at 50 km h.");
    assert_eq!(speak("Alle Datei(en) und Test(s)."), "Alle Datei und Test.");
}

#[test]
fn urls_are_left_out_and_links_keep_their_label() {
    assert_eq!(
        speak("Visit https://example.com/docs today."),
        "Visit today."
    );
    assert_eq!(speak("See (https://example.com)."), "See.");
    assert_eq!(
        speak("Read [the docs](https://x.y/z) now."),
        "Read the docs now."
    );
    assert_eq!(speak("Read [the docs][ref] now."), "Read the docs now.");
    assert_eq!(
        speak("Autolink <https://example.com> here."),
        "Autolink here."
    );
    assert_eq!(speak("Logo ![logo](img/logo.png) here."), "Logo here.");
    assert_eq!(speak("A note[^1] here."), "A note here.");
    assert_eq!(speak("Go to www.example.com now."), "Go to now.");
}

#[test]
fn tables_are_left_out() {
    let raw = "Results:\n\n| Name | Value |\n|------|-------|\n| a | 1 |\n| b | 2 |\n\nDone.";
    assert_eq!(speak(raw), "Results: Done.");
    let no_outer_pipes = "Name | Value\n--- | ---\na | 1\nAfter.";
    assert_eq!(speak(no_outer_pipes), "After.");
}

#[test]
fn list_markers_are_removed_and_items_become_sentences() {
    let raw = "Changes:\n- Faster startup\n* Smaller binary\n+ New icon\n1. First step\n2) Second step\n- [x] Done task\n- [ ] Open task";
    assert_eq!(
        speak(raw),
        "Changes: Faster startup. Smaller binary. New icon. First step. Second step. Done task. Open task."
    );
}

#[test]
fn heading_marks_are_removed() {
    assert_eq!(speak("# Summary\nAll good."), "Summary. All good.");
    assert_eq!(
        speak("### Next steps ###\nTest it."),
        "Next steps. Test it."
    );
    assert_eq!(speak("#hashtag stays a word"), "hashtag stays a word.");
}

#[test]
fn quotes_emphasis_and_rules_are_cleaned() {
    assert_eq!(
        speak("> Quoted **bold** and _italic_ text."),
        "Quoted bold and italic text."
    );
    assert_eq!(speak("One.\n\n---\n\nTwo."), "One. Two.");
    assert_eq!(speak("~~old~~ new"), "old new.");
    assert_eq!(speak("Line one\nline two"), "Line one line two.");
    assert_eq!(
        speak("<details> Summary <br/> text </details>"),
        "Summary text."
    );
}

#[test]
fn emoji_are_left_out() {
    assert_eq!(speak("Done ✅ and shipped 🚀🎉!"), "Done and shipped!");
    assert_eq!(speak("Family 👨‍👩‍👧 here."), "Family here.");
    assert_eq!(speak("Thumbs 👍🏽 up."), "Thumbs up.");
    assert_eq!(speak("A → B"), "A, B.");
}

#[test]
fn identifiers_are_left_out_not_split_into_syllables() {
    assert_eq!(speak("Set max_speak_chars to six."), "Set to six.");
    assert_eq!(
        speak("Call creso_speech::synthesize_text now."),
        "Call now."
    );
    assert_eq!(
        speak("The TtsModelSpec and prepareSpeakableText types."),
        "The and types."
    );
    assert_eq!(speak("Commit 3c350f9 fixed it."), "Commit fixed it.");
    assert_eq!(
        speak("Use Vec<i64> or Option<String> here."),
        "Use or here."
    );
    assert!(!speak("SOME_CONSTANT_VALUE is set").contains("SOME"));
}

#[test]
fn product_names_and_numbers_stay() {
    assert_eq!(
        speak("GitHub and CresoEdit on macOS."),
        "GitHub and CresoEdit on macOS."
    );
    assert_eq!(speak("Closes #141."), "Closes 141.");
    assert_eq!(speak("It costs 5 € or 20 %."), "It costs 5 € or 20 %.");
    assert_eq!(speak("It costs $5 at AT&T."), "It costs $5 at AT&T.");
}

#[test]
fn blocks_end_with_sentence_punctuation() {
    assert_eq!(speak("# Title\nText,"), "Title. Text.");
    assert_eq!(speak("Question?\nAnswer!"), "Question? Answer!");
}

#[test]
fn long_text_is_capped_at_a_sentence_end() {
    let raw = "This is one sentence. ".repeat(1_000);
    let spoken = speak(&raw);
    assert!(spoken.len() <= MAX_SPEAK_CHARS);
    assert!(spoken.ends_with("sentence."));
}

#[test]
fn multibyte_text_is_capped_on_a_char_boundary() {
    let raw = "Grüße äöü ".repeat(2_000);
    let spoken = speak(&raw);
    assert!(spoken.len() <= MAX_SPEAK_CHARS + 1);
    assert!(spoken.ends_with('.'));
}

/// Cases shared with the Remote Companion port (`crates/creso-remote/web/speakable.js`),
/// so phone and desktop read the same words.
#[test]
fn shared_cases_match_the_companion_port() -> Result<(), serde_json::Error> {
    let cases: Vec<(String, String)> = serde_json::from_str(include_str!("cases.json"))?;
    assert!(cases.len() > 40);
    for (input, expected) in cases {
        assert_eq!(speak(&input), expected, "input: {input:?}");
    }
    Ok(())
}
