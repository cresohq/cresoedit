use super::{MAX_SPEAK_CHARS, VoiceLanguage, prepare_speakable_text};

/// English voice.
fn speak(text: &str) -> String {
    prepare_speakable_text(text, VoiceLanguage::English)
}

/// German voice.
fn speak_de(text: &str) -> String {
    prepare_speakable_text(text, VoiceLanguage::German)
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
fn inline_code_keeps_short_terms_and_leaves_out_code() {
    assert_eq!(speak("Run `cargo` now."), "Run cargo now.");
    assert_eq!(
        speak("Call `synthesize_text(id, text)` first."),
        "Call first."
    );
    assert_eq!(speak("Use ``a `b` c`` here."), "Use here.");
    assert_eq!(speak("A stray ` tick."), "A stray tick.");
    assert_eq!(speak("Pass `--release` to it."), "Pass to it.");
    assert_eq!(speak("Run `cargo test --workspace` again."), "Run again.");
    assert_eq!(speak("Set `TtsModelSpec` up."), "Set up.");
    assert_eq!(speak("Use `averyveryverylongtermname1` here."), "Use here.");
}

#[test]
fn short_terms_in_inline_code_are_spoken() {
    assert_eq!(
        speak("Switch to `gpt-5` with `utf-8` and `v2`."),
        "Switch to gpt-5 with utf-8 and v2."
    );
    assert_eq!(
        speak_de("Nimm `gpt-5` mit `utf-8` und `v2`."),
        "Nimm gpt-5 mit U T F 8 und v2."
    );
    assert_eq!(speak("It is `GitHub` now."), "It is GitHub now.");
}

#[test]
fn file_names_are_spoken_in_both_languages() {
    let en = [
        ("Cargo.toml", "Cargo dot toml"),
        ("synthesize.rs", "synthesize dot R S"),
        ("main.rs", "main dot R S"),
        ("README.md", "README dot M D"),
        ("package.json", "package dot json"),
    ];
    let de = [
        ("Cargo.toml", "Cargo Punkt toml"),
        ("synthesize.rs", "synthesize Punkt R S"),
        ("main.rs", "main Punkt R S"),
        ("README.md", "Riedmi Punkt M D"),
        ("package.json", "package Punkt Dschejsen"),
    ];
    for (name, spoken) in en {
        assert_eq!(
            speak(&format!("Open {name} now.")),
            format!("Open {spoken} now.")
        );
        assert_eq!(
            speak(&format!("Open `{name}` now.")),
            format!("Open {spoken} now.")
        );
    }
    for (name, spoken) in de {
        assert_eq!(
            speak_de(&format!("Öffne {name} jetzt.")),
            format!("Öffne {spoken} jetzt.")
        );
        assert_eq!(
            speak_de(&format!("Öffne `{name}` jetzt.")),
            format!("Öffne {spoken} jetzt.")
        );
    }
}

#[test]
fn file_name_parts_are_written_out() {
    assert_eq!(speak("Edit tts_models.rs."), "Edit tts models dot R S.");
    assert_eq!(speak("Edit `index.html`."), "Edit index dot H T M L.");
    assert_eq!(speak("Edit `app.test.ts`."), "Edit app dot test dot T S.");
    assert_eq!(
        speak("Edit `.env` and `.gitignore`."),
        "Edit dot env and dot gitignore."
    );
    assert_eq!(speak_de("Die `.env` fehlt."), "Die Punkt env fehlt.");
    assert_eq!(
        speak_de("Die LICENSE.txt fehlt."),
        "Die Leisens Punkt T X T fehlt."
    );
}

#[test]
fn paths_are_spoken_as_their_last_segment() {
    assert_eq!(
        speak("I changed crates/creso-speech/src/synthesize.rs and Cargo.toml."),
        "I changed synthesize dot R S and Cargo dot toml."
    );
    assert_eq!(
        speak_de("Ich habe crates/creso-speech/src/synthesize.rs und Cargo.toml geändert."),
        "Ich habe synthesize Punkt R S und Cargo Punkt toml geändert."
    );
    assert_eq!(
        speak("Edit `~/.config/cresoedit/config.toml` first."),
        "Edit config dot toml first."
    );
    assert_eq!(
        speak_de("Bearbeite ~/.config/cresoedit/config.toml zuerst."),
        "Bearbeite config Punkt toml zuerst."
    );
    assert_eq!(
        speak("See ~/.config/cresoedit for it."),
        "See cresoedit for it."
    );
    assert_eq!(speak("Open /usr/local/bin today."), "Open bin today.");
    assert_eq!(
        speak_de("Öffne `/usr/local/bin` heute."),
        "Öffne bin heute."
    );
    assert_eq!(
        speak("Edit src/main.rs, then build."),
        "Edit main dot R S, then build."
    );
    assert_eq!(
        speak(r"Open C:\Users\me\notes.txt now."),
        "Open notes dot T X T now."
    );
    assert_eq!(speak("Go to ~/ now."), "Go to now.");
}

#[test]
fn numbers_are_never_dropped() {
    for (raw, spoken) in [
        ("Set it to `42` now.", "Set it to 42 now."),
        ("Set it to **42** now.", "Set it to 42 now."),
        ("Set it to `3.5` now.", "Set it to 3.5 now."),
        ("Set it to `8080` now.", "Set it to 8080 now."),
        ("Wait `200 ms` now.", "Wait 200 ms now."),
        ("Wait `200ms` now.", "Wait 200ms now."),
        ("It fixes `#141` now.", "It fixes 141 now."),
        ("Use `v1.2.0` now.", "Use version 1.2.0 now."),
        ("Use v1.2.0 now.", "Use version 1.2.0 now."),
        ("Use `v2` now.", "Use v2 now."),
        ("Use `20 %` now.", "Use 20 % now."),
        ("Use `-1` now.", "Use -1 now."),
        ("Use `1_000_000` now.", "Use 1000000 now."),
        ("Use 1_000 now.", "Use 1000 now."),
    ] {
        assert_eq!(speak(raw), spoken, "{raw}");
    }
    for (raw, spoken) in [
        ("Setze es auf `42`.", "Setze es auf 42."),
        ("Setze es auf **42**.", "Setze es auf 42."),
        ("Setze es auf `3.5`.", "Setze es auf 3.5."),
        ("Port `8080` ist frei.", "Port 8080 ist frei."),
        ("Warte `200 ms` lang.", "Warte 200 ms lang."),
        ("Das schließt `#141`.", "Das schließt 141."),
        ("Nimm `v1.2.0` oder `v2`.", "Nimm Version 1.2.0 oder v2."),
    ] {
        assert_eq!(speak_de(raw), spoken, "{raw}");
    }
}

#[test]
fn conjunctions_next_to_left_out_code_go_too() {
    assert_eq!(
        speak("I changed `max_speak_chars` and Cargo.toml."),
        "I changed Cargo dot toml."
    );
    assert_eq!(
        speak("I changed the docs and `max_speak_chars`."),
        "I changed the docs."
    );
    assert_eq!(
        speak_de("Ich habe `max_speak_chars` und die Doku geändert."),
        "Ich habe die Doku geändert."
    );
    assert_eq!(
        speak_de("Nimm `foo_bar` oder `baz_qux`, dann geht es."),
        "Nimm, dann geht es."
    );
    assert_eq!(speak("See <https://a.b> and <https://c.d>."), "See.");
    // Conjunctions between spoken words stay, also next to emoji.
    assert_eq!(speak("Done ✅ and shipped!"), "Done and shipped!");
    assert_eq!(speak("Tea and `cake`."), "Tea and cake.");
    assert_eq!(
        speak("I fixed `foo_bar`, and it works."),
        "I fixed, and it works."
    );
}

#[test]
fn slashes_between_words_and_abbreviations_stay() {
    assert_eq!(speak("Input/output works."), "Input output works.");
    assert_eq!(speak_de("Das ist d.h. gut."), "Das ist d.h. gut.");
    assert_eq!(speak("That is, i.e. fine."), "That is, i.e. fine.");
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
        "The types."
    );
    assert_eq!(speak("Commit 3c350f9 fixed it."), "Commit fixed it.");
    assert_eq!(speak("Commit `3c350f9` fixed it."), "Commit fixed it.");
    assert_eq!(speak("Use Vec<i64> or Option<String> here."), "Use here.");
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
/// so phone and desktop read the same words. Each case is `[input, expected]` for both
/// languages, or `[input, english, german]` when the voice's language changes the words.
#[test]
fn shared_cases_match_the_companion_port() -> Result<(), serde_json::Error> {
    let cases: Vec<Vec<String>> = serde_json::from_str(include_str!("cases.json"))?;
    assert!(cases.len() > 80);
    let mut mismatches = Vec::new();
    for case in &cases {
        let (input, english, german) = match case.as_slice() {
            [input, both] => (input, both, both),
            [input, english, german] => (input, english, german),
            _ => {
                mismatches.push(format!("malformed case {case:?}"));
                continue;
            }
        };
        for (spoken, expected) in [(speak(input), english), (speak_de(input), german)] {
            if spoken != *expected {
                mismatches.push(format!("{input:?} → {spoken:?}, expected {expected:?}"));
            }
        }
    }
    assert!(mismatches.is_empty(), "{mismatches:#?}");
    Ok(())
}
