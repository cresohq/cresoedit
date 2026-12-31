use super::rewrite;
use crate::phrases::Language;

#[test]
fn spells_unpronounceable_extensions_in_german_and_english() {
    assert_eq!(
        rewrite("Ich habe read aloud.rs geändert.", Some(Language::German)),
        "Ich habe read aloud Punkt R S geändert."
    );
    assert_eq!(
        rewrite("I updated read aloud.rs.", Some(Language::English)),
        "I updated read aloud dot R S."
    );
    assert_eq!(
        rewrite(
            "Dateien: App.kt, Chat.tsx, style.scss und README.md.",
            Some(Language::German)
        ),
        "Dateien: App Punkt K T, Chat Punkt T S X, style Punkt S C S S und README Punkt M D."
    );
    assert_eq!(
        rewrite("Er versucht \".rs\" zu lesen.", Some(Language::German)),
        "Er versucht \"Punkt R S\" zu lesen."
    );
}

#[test]
fn keeps_pronounceable_extensions_as_words_and_handles_chains() {
    assert_eq!(
        rewrite(
            "Siehe Cargo.toml, package.json und build.gradle.kts.",
            Some(Language::German)
        ),
        "Siehe Cargo Punkt toml, package Punkt json und build Punkt gradle Punkt K T S."
    );
    assert_eq!(
        rewrite(
            "Check archive.tar.gz and types.d.ts!",
            Some(Language::English)
        ),
        "Check archive dot tar dot G Z and types dot D dot T S!"
    );
    assert_eq!(
        rewrite("main.c and header.h", Some(Language::English)),
        "main dot C and header dot H"
    );
}

#[test]
fn leaves_prose_abbreviations_and_versions_alone() {
    for (text, language) in [
        (
            "Das ist z.B. am 3. Mai in v4.5.0 fertig.",
            Some(Language::German),
        ),
        ("The server runs on 127.0.0.1.", Some(Language::English)),
        ("Hello.World stays untouched.", Some(Language::English)),
        ("Use session.me and chat.ref.", Some(Language::English)),
        ("See a.c. and e.g. here.", Some(Language::English)),
        ("Kein Punkt hier", Some(Language::German)),
    ] {
        assert_eq!(rewrite(text, language), text, "{text}");
    }
}

#[test]
fn supports_other_languages() {
    assert_eq!(
        rewrite("Voir lib.rs.", Some(Language::French)),
        "Voir lib point R S."
    );
    assert_eq!(
        rewrite("查看 main.rs。", Some(Language::Chinese)),
        "查看 main 点 R S。"
    );
}
