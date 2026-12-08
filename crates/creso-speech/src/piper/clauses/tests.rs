use super::{Clause, MAX_CLAUSE_CHARS, MAX_SENTENCE_CHARS, Terminator, split_sentences};

fn clause(text: &str, terminator: Terminator) -> Clause {
    Clause {
        text: text.to_owned(),
        terminator,
    }
}

#[test]
fn splits_sentences_and_keeps_clause_punctuation() {
    let sentences =
        split_sentences("Ich habe die Datei gespeichert, und alles läuft. Wie spät ist es?");
    assert_eq!(
        sentences,
        vec![
            vec![
                clause("Ich habe die Datei gespeichert", Terminator::Comma),
                clause("und alles läuft", Terminator::Period),
            ],
            vec![clause("Wie spät ist es", Terminator::Question)],
        ]
    );
}

#[test]
fn colons_and_semicolons_are_clauses_not_sentences() {
    let sentences = split_sentences("Changes: faster; smaller! Done");
    assert_eq!(
        sentences,
        vec![
            vec![
                clause("Changes", Terminator::Colon),
                clause("faster", Terminator::Semicolon),
                clause("smaller", Terminator::Exclamation),
            ],
            vec![clause("Done", Terminator::None)],
        ]
    );
}

#[test]
fn punctuation_inside_words_does_not_split() {
    let sentences = split_sentences("Version 2.3 kam um 12:30 an, a,b bleibt.");
    assert_eq!(
        sentences,
        vec![vec![
            clause("Version 2.3 kam um 12:30 an", Terminator::Comma),
            clause("a,b bleibt", Terminator::Period),
        ]]
    );
}

#[test]
fn abbreviations_do_not_end_sentences() {
    let sentences = split_sentences("Das ist z.B. gut. Mr. Smith, e.g. here, etc. too.");
    assert_eq!(sentences.len(), 2);
    assert_eq!(
        sentences.first().map(Vec::as_slice),
        Some(&[clause("Das ist z.B. gut", Terminator::Period)][..])
    );
}

#[test]
fn punctuation_runs_count_once_as_their_strongest_mark() {
    assert_eq!(
        split_sentences("Really?! Yes... ok"),
        vec![
            vec![clause("Really", Terminator::Question)],
            vec![clause("Yes", Terminator::Period)],
            vec![clause("ok", Terminator::None)],
        ]
    );
    assert_eq!(
        split_sentences("Wait ?"),
        vec![vec![clause("Wait", Terminator::Question)]]
    );
}

#[test]
fn empty_and_punctuation_only_text_gives_no_sentences() {
    assert_eq!(split_sentences(""), Vec::<Vec<Clause>>::new());
    assert_eq!(split_sentences(" , . ! "), Vec::<Vec<Clause>>::new());
}

#[test]
fn over_long_clauses_and_sentences_are_cut() {
    let words = "wort ".repeat(400);
    let sentences = split_sentences(&words);
    assert!(sentences.len() > 1);
    for sentence in &sentences {
        let chars: usize = sentence.iter().map(|c| c.text.chars().count()).sum();
        assert!(chars <= MAX_SENTENCE_CHARS + MAX_CLAUSE_CHARS);
        assert!(
            sentence
                .iter()
                .all(|c| c.text.chars().count() <= MAX_CLAUSE_CHARS)
        );
    }
    let total: usize = sentences
        .iter()
        .flatten()
        .map(|c| c.text.split_whitespace().count())
        .sum();
    assert_eq!(total, 400);
}
