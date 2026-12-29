use creso_remote::{LiveAnswer, LiveRequest};

use super::Language;
use crate::speakable::{Piece, pieces_of};
use crate::spoken_language::language_of;

#[test]
fn tags_choose_the_language_and_everything_else_is_english() {
    for (tags, language) in [
        (["de", "de-DE", "de_AT", "DE"], Language::German),
        (["en-US", "", "den", "pl-PL"], Language::English),
        (["fr", "fr-CA", "fr_FR", "FR"], Language::French),
        (["es", "es-ES", "es-419", "es_MX"], Language::Spanish),
        (["it", "it-IT", "it-CH", "IT"], Language::Italian),
        (["pt", "pt-BR", "pt-PT", "pt_BR"], Language::Portuguese),
        (["ru", "ru-RU", "ru-DE", "RU"], Language::Russian),
        (
            ["zh-CN", "zh-Hans-CN", "zh-Hant-TW", "zh"],
            Language::Chinese,
        ),
        (["ja", "ja-JP", "ja_JP", "JA"], Language::Japanese),
        (["ko", "ko-KR", "ko_KR", "KO"], Language::Korean),
    ] {
        for tag in tags {
            assert_eq!(Language::from_tag(tag), language, "{tag}");
        }
    }
    assert_eq!(Language::known("pl-PL"), None);
}

fn request(answer: LiveAnswer, plan: bool, command: bool) -> LiveRequest {
    LiveRequest {
        id: String::new(),
        workspace_id: String::new(),
        chat_id: String::new(),
        request_id: String::new(),
        project: String::from("Shop"),
        chat: String::from("Tests"),
        plan,
        command,
        title: String::from("Run command"),
        detail: String::from("cargo test"),
        answer,
        allow_option: None,
        reject_option: None,
    }
}

#[test]
fn the_question_fits_how_a_request_may_be_answered() {
    let english = |answer, plan, command| {
        Language::English
            .request(&request(answer, plan, command))
            .join(" ")
    };
    for (question, expected) in [
        (
            english(LiveAnswer::Voice, false, true),
            "The chat Tests in Shop wants to run this command: cargo test. Is that okay?",
        ),
        (
            english(LiveAnswer::Voice, true, false),
            "The chat Tests in Shop has a plan: Run command: cargo test. Is that okay?",
        ),
        (
            english(LiveAnswer::Tap, false, true),
            "The chat Tests in Shop wants to do something: Run command. You need to tap on the \
             phone for that.",
        ),
        (
            english(LiveAnswer::Computer, true, false),
            "The chat Tests in Shop has a plan: Run command. You can only answer that on the \
             computer.",
        ),
    ] {
        assert_eq!(question, expected);
    }
}

#[test]
fn a_language_without_spoken_answers_asks_for_a_tap_or_the_computer() {
    let languages = Language::ALL.into_iter();
    for language in languages.filter(|language| language.spoken_answers().is_none()) {
        let phrases = language.phrases();
        for (answer, end) in [
            (LiveAnswer::Voice, phrases.needs_tap),
            (LiveAnswer::Tap, phrases.needs_tap),
            (LiveAnswer::Computer, phrases.needs_computer),
        ] {
            for plan in [false, true] {
                let question = language.request(&request(answer, plan, true));
                assert_eq!(
                    question.last().map(String::as_str),
                    Some(end),
                    "{language:?}"
                );
                let start = question.first().map_or_default(String::as_str);
                assert!(start.contains("Tests") && start.contains("Shop"), "{start}");
            }
        }
    }
}

/// Catches a sentence that landed in the table of another language.
#[test]
fn the_sentences_of_a_language_are_in_it() {
    for language in Language::ALL {
        let phrases = language.phrases();
        let sentences = [
            phrases.greeting,
            phrases.one_moment,
            phrases.still_working,
            phrases.code,
            phrases.table,
            phrases.agent_failed,
            phrases.no_answer,
            phrases.needs_tap,
            phrases.needs_computer,
        ];
        assert_eq!(
            language_of(&sentences.join(" ")),
            Some(language),
            "{language:?}"
        );
        for sentence in sentences {
            let spoken: Vec<String> = pieces_of(sentence, phrases.link)
                .into_iter()
                .filter_map(|piece| match piece {
                    Piece::Say(text) => Some(text),
                    Piece::Code | Piece::Table => None,
                })
                .collect();
            let spoken = spoken.join(if crate::speakable::ends_wide(sentence) {
                ""
            } else {
                " "
            });
            assert_eq!(spoken, sentence, "{language:?}");
        }
    }
}
