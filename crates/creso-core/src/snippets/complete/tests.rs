use std::path::{Path, PathBuf};

use super::{
    indent_unit, is_snippet_file, match_snippets, snippet_language_id, user_snippet_file_name,
};
use crate::snippets::{IndentUnit, Snippet, SnippetScope, SnippetSource};
use crate::{ALL_LANGUAGES, LanguageId};

fn snippet(name: &str, prefixes: &[&str], scope: SnippetScope) -> Snippet {
    Snippet {
        name: name.to_owned(),
        prefixes: prefixes.iter().map(|prefix| (*prefix).to_owned()).collect(),
        body: String::new(),
        description: None,
        scope,
        source: SnippetSource::User,
        path: PathBuf::from("rust.json"),
    }
}

fn labels(matches: &[super::SnippetMatch<'_>]) -> Vec<(String, String)> {
    matches
        .iter()
        .map(|matched| (matched.prefix.to_owned(), matched.snippet.name.clone()))
        .collect()
}

#[test]
fn matches_prefixes_case_sensitive_first_then_shorter() {
    let rust = SnippetScope::Languages(vec![LanguageId::Rust]);
    let snippets = vec![
        snippet("For each", &["foreach", "fe"], rust.clone()),
        snippet("For", &["for"], rust.clone()),
        snippet("Format", &["Format"], rust),
        snippet(
            "Python for",
            &["for"],
            SnippetScope::Languages(vec![LanguageId::Python]),
        ),
        snippet("Global", &["fo"], SnippetScope::AllLanguages),
        snippet("Nameless", &[], SnippetScope::AllLanguages),
    ];
    let found = match_snippets(&snippets, LanguageId::Rust, "fo", 10);
    assert_eq!(
        labels(&found),
        [
            ("fo".into(), "Global".into()),
            ("for".into(), "For".into()),
            ("foreach".into(), "For each".into()),
            ("Format".into(), "Format".into()),
        ]
    );
    // The full prefix still matches (unlike buffer words).
    assert_eq!(
        labels(&match_snippets(&snippets, LanguageId::Rust, "for", 1)),
        [("for".into(), "For".into())]
    );
    assert_eq!(match_snippets(&snippets, LanguageId::Rust, "", 10).len(), 0);
    assert_eq!(
        match_snippets(&snippets, LanguageId::Rust, "fo", 0).len(),
        0
    );
    assert_eq!(
        match_snippets(&snippets, LanguageId::Go, "for", 10).len(),
        0
    );
}

#[test]
fn indent_unit_follows_editor_settings() {
    assert_eq!(indent_unit(2, false), IndentUnit::Spaces(2));
    assert_eq!(indent_unit(0, false), IndentUnit::Spaces(1));
    assert_eq!(indent_unit(4, true), IndentUnit::Tab);
}

#[test]
fn every_language_has_a_snippet_file_that_maps_back() {
    for &language in ALL_LANGUAGES {
        let id = snippet_language_id(language);
        assert_eq!(LanguageId::from_vscode_id(id), Some(language), "{id}");
    }
    assert_eq!(
        user_snippet_file_name(LanguageId::Tsx),
        "typescriptreact.json"
    );
}

#[test]
fn recognizes_snippet_files() {
    let user = Path::new("/support/snippets");
    assert!(is_snippet_file(
        Path::new("/support/snippets/rust.json"),
        user
    ));
    assert!(is_snippet_file(
        Path::new("/repo/.vscode/x.code-snippets"),
        user
    ));
    assert!(!is_snippet_file(
        Path::new("/repo/.vscode/settings.json"),
        user
    ));
    assert!(!is_snippet_file(
        Path::new("/support/snippets/readme.md"),
        user
    ));
}
