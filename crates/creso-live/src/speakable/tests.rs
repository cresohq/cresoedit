use proptest::prelude::*;

use super::{Piece, Speakable};

fn say(text: &str) -> Piece {
    Piece::Say(text.to_owned())
}

fn all(text: &str) -> Vec<Piece> {
    let mut speakable = Speakable::default();
    let mut pieces = speakable.push(text);
    pieces.extend(speakable.finish());
    pieces
}

#[test]
fn a_sentence_is_ready_while_the_next_one_is_written() {
    let mut speakable = Speakable::default();
    assert_eq!(speakable.push("Moment, ich"), []);
    assert_eq!(speakable.push(" schaue nach."), [], "might be 3.5");
    assert_eq!(speakable.push(" Zwei"), [say("Moment, ich schaue nach.")]);
    assert_eq!(speakable.finish(), [say("Zwei")]);
    assert_eq!(speakable.finish(), []);
}

#[test]
fn abbreviations_numbers_and_versions_do_not_end_a_sentence() {
    assert_eq!(
        all("Das ist z.B. am 3. Mai in v4.5.0 fertig. Danach geht es weiter."),
        [
            say("Das ist z.B. am 3. Mai in v4.5.0 fertig."),
            say("Danach geht es weiter.")
        ]
    );
    assert_eq!(
        all("Fertig seit 2026. Gut."),
        [say("Fertig seit 2026."), say("Gut.")]
    );
}

#[test]
fn code_and_tables_are_announced_once_and_left_out() {
    let text = "So geht es:\n```rust\nfn main() { panic!(); }\n\nlet x = 1.\n```\nFertig.\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\nDas war es.";
    assert_eq!(
        all(text),
        [
            say("So geht es:"),
            Piece::Code,
            say("Fertig."),
            Piece::Table,
            say("Das war es.")
        ]
    );
}

#[test]
fn a_tiny_sentence_is_spoken_with_the_next_one() {
    let mut speakable = Speakable::default();
    assert_eq!(speakable.push("Gerne. Ich"), []);
    assert_eq!(
        speakable.push(" starte einen Chat. Okay. "),
        [say("Gerne. Ich starte einen Chat.")]
    );
    assert_eq!(speakable.finish(), [say("Okay.")]);
}

#[test]
fn an_unfinished_code_block_is_never_spoken() {
    let mut speakable = Speakable::default();
    assert_eq!(speakable.push("``"), []);
    assert_eq!(speakable.push("`sh"), []);
    assert_eq!(speakable.push("\nrm -rf /"), [Piece::Code]);
    assert_eq!(speakable.finish(), []);
}

#[test]
fn markdown_links_paths_and_hashes_are_shortened() {
    assert_eq!(
        all(
            "- **Fertig:** siehe [PR 12](https://example.com/12) und `crates/creso-live/src/lib.rs`."
        ),
        [say("Fertig: siehe PR 12 und lib.rs.")]
    );
    assert_eq!(
        all("Commit 0d3f2ba2ab12cd34 liegt auf https://example.com/a.b. Tests und/oder Doku ✅"),
        [say("Commit liegt auf Link."), say("Tests und/oder Doku")]
    );
    assert_eq!(
        all("## Stand\n1. Erstens\n2. Zweitens"),
        [say("Stand Erstens Zweitens")]
    );
    assert_eq!(all("---\n✅\n"), []);
}

#[test]
fn a_text_without_an_end_is_cut_between_words() {
    let pieces = all(&"wort ".repeat(100));
    assert!(pieces.len() > 1);
    for piece in pieces {
        let Piece::Say(text) = piece else {
            continue;
        };
        assert!(text.chars().count() <= super::LONGEST_SENTENCE);
        assert!(text.split(' ').all(|word| word == "wort"));
    }
}

proptest! {
    /// How the reply is cut into deltas does not change what is said.
    #[test]
    fn deltas_do_not_matter(text in "[a-z0-9 .!?`|*#\n]{0,120}", cut in 1_usize..9) {
        let mut speakable = Speakable::default();
        let chars: Vec<char> = text.chars().collect();
        let mut pieces = Vec::new();
        for chunk in chars.chunks(cut) {
            pieces.extend(speakable.push(&chunk.iter().collect::<String>()));
        }
        pieces.extend(speakable.finish());
        prop_assert_eq!(pieces, all(&text));
    }
}
