use std::collections::HashSet;

use proptest::prelude::*;

use super::plural::{FEW, MANY, ONE, OTHER, PluralRule};
use super::*;

#[test]
fn keys_are_sorted_and_found() {
    assert!(KEYS.iter().is_sorted_by(|a, b| a.name < b.name));
    for (index, key) in KEYS.iter().enumerate() {
        assert_eq!(find(key.name), index, "{}", key.name);
    }
    assert_eq!(find("no.such.key"), KEYS.len());
}

#[test]
fn every_language_has_a_text_for_every_key() {
    let codes: HashSet<_> = LANGUAGES.iter().map(|language| language.code).collect();
    assert_eq!(codes.len(), LANGUAGES.len());
    for language in LANGUAGES {
        assert_eq!(language.texts.len(), KEYS.len(), "{}", language.code);
        assert_ne!(language.name, "");
    }
}

#[test]
fn english_is_the_default_and_codes_round_trip() {
    assert_eq!(Language::default().code(), "en");
    for language in Language::all() {
        assert_eq!(Language::from_code(language.code()), Some(language));
    }
    assert_eq!(Language::from_code("tlh"), None);
}

#[test]
fn a_system_locale_finds_its_language() {
    let code = |locale| Language::for_system_locale(locale).map(Language::code);
    for simplified in [
        "zh-Hans-CN",
        "zh-Hans-DE",
        "zh-CN",
        "zh_CN.UTF-8",
        "zh_SG",
        "ZH-hans",
    ] {
        assert_eq!(code(simplified), Some("zh-CN"), "{simplified}");
    }
    for english in ["en", "en-US", "en_GB.UTF-8", "en_US@euro"] {
        assert_eq!(code(english), Some("en"), "{english}");
    }
    // Traditional Chinese is a language of its own, and CresoEdit has no German.
    for missing in [
        "zh-Hant-TW",
        "zh-TW",
        "zh_HK.UTF-8",
        "de-DE",
        "eng",
        "C",
        "",
    ] {
        assert_eq!(code(missing), None, "{missing}");
    }
}

#[test]
fn pseudo_language_marks_texts_and_keeps_placeholders() {
    let Some(pseudo) = Language::from_code("en-XA") else {
        return;
    };
    for (index, key) in KEYS.iter().enumerate() {
        let text = pseudo.text(Key(index), None);
        assert!(text.starts_with('[') && text.ends_with(']'), "{text}");
        for name in key.placeholders {
            assert!(text.contains(&format!("{{{name}}}")), "{text}");
        }
    }
}

#[test]
fn a_saved_text_matches_its_key_in_every_language() {
    let key = Key::plain("common.cancel");
    for language in Language::all() {
        assert!(key.matches(language.text(key, None)), "{}", language.code());
    }
    assert!(!key.matches("Something else"));
}

#[test]
fn a_formatted_text_matches_its_key_in_every_language() {
    let key = Key::with_values("agents.unattended.cli_is_not_installed", &["provider"]);
    for language in Language::all() {
        let text = language.text(key, None).replace("{provider}", "Codex");
        assert!(key.matches_with(&text, &[("provider", &"Codex")]), "{text}");
        assert!(
            !key.matches_with(&text, &[("provider", &"Claude")]),
            "{text}"
        );
    }
}

#[test]
fn library_labels_are_translated_by_their_english_text() {
    assert_eq!(library_text_in(Language::default(), "Commit"), "Commit");
    let Some(pseudo) = Language::from_code("en-XA") else {
        return;
    };
    assert_ne!(library_text_in(pseudo, "Commit"), "Commit");
    assert_eq!(library_text_in(pseudo, "Not a label"), "Not a label");
}

#[test]
fn library_labels_are_listed_once() {
    let mut labels = HashSet::new();
    for (index, key) in KEYS.iter().enumerate() {
        if key.name.starts_with("library.") {
            let text = Language::default().text(Key(index), None);
            assert!(labels.insert(text), "{} is listed twice", key.name);
        }
    }
    assert!(!labels.is_empty());
}

#[test]
fn placeholders_are_replaced_by_name() {
    let text = format::substitute("{b} of {a}, {b}", &[("a", &3), ("b", &"x")]);
    assert_eq!(text, "x of 3, x");
}

#[test]
fn values_are_not_substituted_again_and_unknown_braces_stay() {
    let text = format::substitute("{a} {c} { } {", &[("a", &"{b}"), ("b", &"no")]);
    assert_eq!(text, "{b} {c} { } {");
}

#[test]
fn names_match_in_any_order() {
    assert!(same_names(&["a", "b"], &["b", "a"]));
    assert!(!same_names(&["a", "b"], &["a"]));
    assert!(!same_names(&["a", "b"], &["a", "c"]));
}

#[test]
fn plural_rules_follow_cldr() {
    let forms = |rule: PluralRule, counts: &[u64]| -> Vec<usize> {
        counts.iter().map(|count| rule.form(*count)).collect()
    };
    assert_eq!(forms(PluralRule::Other, &[0, 1, 2]), [OTHER; 3]);
    assert_eq!(forms(PluralRule::OneOther, &[0, 1, 2]), [OTHER, ONE, OTHER]);
    assert_eq!(
        forms(PluralRule::ZeroOneOther, &[0, 1, 2]),
        [ONE, ONE, OTHER]
    );
    assert_eq!(
        forms(PluralRule::EastSlavic, &[1, 2, 5, 11, 12, 21, 22]),
        [ONE, FEW, MANY, MANY, MANY, ONE, FEW]
    );
    assert_eq!(
        forms(PluralRule::Polish, &[1, 2, 5, 12, 21, 22]),
        [ONE, FEW, MANY, MANY, MANY, FEW]
    );
}

proptest! {
    #[test]
    fn substitution_keeps_text_without_braces(text in "[^{]*", value in ".*") {
        prop_assert_eq!(format::substitute(&text, &[("a", &value)]), text);
    }

    #[test]
    fn substitution_never_panics(text in ".*", value in ".*") {
        let _ = format::substitute(&text, &[("a", &value)]);
    }
}
