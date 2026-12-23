use super::{Segment, speech_text};

fn segment(text: &str, no_speech_prob: f32) -> Segment {
    Segment {
        text: text.to_owned(),
        no_speech_prob,
    }
}

#[test]
fn no_segments_give_no_text() {
    assert_eq!(speech_text(&[], ""), "");
    assert_eq!(speech_text(&[segment("  ", 0.0)], ""), "");
}

#[test]
fn speech_segments_are_trimmed_and_joined() {
    let segments = [
        segment(" Hello there.", 0.01),
        segment("", 0.9),
        segment(" How are you?", 0.02),
    ];
    assert_eq!(speech_text(&segments, ""), "Hello there. How are you?");
}

#[test]
fn known_silence_phrases_marked_as_no_speech_are_dropped() {
    // Whisper's output on an all-zero take scores about 0.94.
    assert_eq!(speech_text(&[segment(" you", 0.94)], ""), "");
    assert_eq!(speech_text(&[segment(" Thank you.", 0.7)], ""), "");
    assert_eq!(
        speech_text(
            &[
                segment(" Thanks for watching!", 0.7),
                segment(" Bye.", 0.95)
            ],
            ""
        ),
        ""
    );
    assert_eq!(
        speech_text(&[segment(" Untertitel im Auftrag des ZDF, 2017", 0.8)], ""),
        ""
    );
}

#[test]
fn any_text_is_dropped_when_every_segment_is_no_speech() {
    assert_eq!(speech_text(&[segment(" Some words.", 0.6)], ""), "");
    assert_eq!(
        speech_text(&[segment(" One.", 0.9), segment("   ", 0.0)], ""),
        ""
    );
}

#[test]
fn short_real_utterances_are_kept() {
    for word in ["Yes.", "Ja.", "Okay.", "No"] {
        assert_eq!(speech_text(&[segment(word, 0.05)], ""), word);
    }
    // A quiet "ja" scored 0.44 with the small model and must still pass.
    assert_eq!(speech_text(&[segment(" Yeah", 0.44)], ""), "Yeah");
    assert_eq!(
        speech_text(&[segment(" Thank you.", 0.01)], ""),
        "Thank you."
    );
}

#[test]
fn one_speech_segment_keeps_the_whole_take() {
    let segments = [segment(" Fix the bug.", 0.02), segment(" Thank you.", 0.7)];
    assert_eq!(speech_text(&segments, ""), "Fix the bug. Thank you.");
}

#[test]
fn subtitle_credits_are_dropped_from_real_takes() {
    let segments = [
        segment(" Mach bitte einen Commit.", 0.02),
        segment(" Untertitel im Auftrag des ZDF, 2021", 0.02),
    ];
    assert_eq!(speech_text(&segments, ""), "Mach bitte einen Commit.");
    let segments = [
        segment(" Untertitel der Amara.org-Community", 0.1),
        segment(" Run the tests.", 0.1),
        segment(" Vielen Dank fürs Zuschauen!", 0.1),
    ];
    assert_eq!(speech_text(&segments, ""), "Run the tests.");
}

#[test]
fn a_segment_that_repeats_the_prompt_is_dropped() {
    let prompt = "CresoEdit, Rust, Cargo, Clippy, Git";
    let segments = [
        segment(" Starte cargo clippy.", 0.05),
        segment(" Rust, Cargo, Clippy, Git.", 0.05),
    ];
    assert_eq!(speech_text(&segments, prompt), "Starte cargo clippy.");
}

#[test]
fn a_sentence_that_mentions_a_credit_phrase_stays() {
    let segments = [segment(
        " Add a Thanks for watching message to the end screen.",
        0.02,
    )];
    assert_eq!(
        speech_text(&segments, ""),
        "Add a Thanks for watching message to the end screen."
    );
}

#[test]
fn ordinary_thanks_and_credits_words_stay() {
    let segments = [segment(" Danke, und füge Untertitel hinzu.", 0.05)];
    assert_eq!(
        speech_text(&segments, ""),
        "Danke, und füge Untertitel hinzu."
    );
}

#[test]
fn broadcaster_copyright_lines_are_dropped() {
    for credit in [
        " Copyright WDR 2020",
        " Copyright WDR 2021.",
        " © WDR 2020",
        " SWR 2021",
        " WDR mediagroup GmbH im Auftrag des WDR, 2021",
    ] {
        let segments = [segment(" Mach das bitte.", 0.02), segment(credit, 0.02)];
        assert_eq!(speech_text(&segments, ""), "Mach das bitte.", "{credit}");
    }
}

#[test]
fn credits_at_the_end_of_a_spoken_segment_are_cut_off() {
    for text in [
        " Mach das bitte. Copyright WDR 2020",
        " Mach das bitte. Copyright WDR 2020. Copyright WDR 2020.",
        " Mach das bitte. Untertitel der Amara.org-Community",
    ] {
        assert_eq!(
            speech_text(&[segment(text, 0.02)], ""),
            "Mach das bitte.",
            "{text}"
        );
    }
}

#[test]
fn dictated_sentences_about_broadcasters_and_years_stay() {
    for text in [
        "Schreib Copyright WDR 2020 in den Footer.",
        "Copyright WDR im Footer anzeigen.",
        "Ändere das Copyright. Es ist 2020.",
        "Öffne die Seite vom WDR.",
        "Copyright 2020",
        "Was läuft im ZDF?",
    ] {
        assert_eq!(speech_text(&[segment(text, 0.02)], ""), text);
    }
}
