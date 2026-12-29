use super::{Answer, parse_answer};
use crate::phrases::Language::{self, English, German};

#[test]
fn clear_answers_are_understood() {
    for (language, yes) in [
        (German, "Ja"),
        (German, "ja, bitte"),
        (German, "Okay, mach das"),
        (German, "Ja, erlauben"),
        (German, "Yes."),
        (English, "Yes."),
        (English, "Go ahead"),
        (English, "do it please"),
        (English, "Okay"),
    ] {
        assert_eq!(parse_answer(yes, language), Answer::Yes, "{yes}");
    }
    for (language, no) in [
        (German, "Nein"),
        (German, "nee lieber nicht"),
        (German, "Mach das nicht"),
        (German, "Stopp"),
        (English, "No, don't"),
        (English, "Don’t do it"),
        (English, "Stop"),
    ] {
        assert_eq!(parse_answer(no, language), Answer::No, "{no}");
    }
}

#[test]
fn everything_else_is_no_answer() {
    for (language, unclear) in [
        (German, ""),
        (German, "ähm"),
        (German, "ja nein"),
        (German, "bitte"),
        (German, "kein Problem"),
        (German, "was macht das genau?"),
        (German, "ja aber nur wenn die Tests laufen"),
        (German, "ich glaube ja"),
        (German, "ja ja ja ja ja ja ja ja"),
        (English, "no problem"),
    ] {
        assert_eq!(
            parse_answer(unclear, language),
            Answer::Unclear,
            "{unclear}"
        );
    }
}

#[test]
fn words_of_another_language_are_no_answer() {
    for (language, other) in [
        (German, "do it"),
        (German, "go"),
        (German, "not"),
        (English, "ja"),
        (English, "tu das"),
        (English, "ne"),
        (English, "mach das"),
    ] {
        assert_eq!(parse_answer(other, language), Answer::Unclear, "{other}");
    }
}

#[test]
fn a_language_without_checked_words_takes_no_answer() {
    let answers = [
        "Oui",
        "Sí",
        "Sì",
        "Sim",
        "Да",
        "是",
        "好的",
        "はい",
        "네",
        "Non",
        "No",
        "Нет",
        "不",
        "いいえ",
        "아니요",
        "Yes",
        "Ja",
        "Okay",
        "OK",
    ];
    let unchecked = |language: &Language| ![German, English].contains(language);
    for language in Language::ALL.into_iter().filter(unchecked) {
        assert!(language.spoken_answers().is_none(), "{language:?}");
        for answer in answers {
            assert_eq!(
                parse_answer(answer, language),
                Answer::Unclear,
                "{language:?}: {answer}"
            );
        }
    }
}
