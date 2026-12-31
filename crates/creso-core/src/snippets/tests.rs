use std::error::Error;
use std::fs;
use std::path::Path;

use super::{
    EMPTY_SNIPPET_FILE, EntryProblem, Snippet, SnippetError, SnippetScope, SnippetSource,
    ensure_user_snippet_file, jsonc_to_json, load_project_snippets, load_user_snippets,
    merge_snippets, parse_global_snippet_file, parse_language_snippet_file, parse_scope,
};
use crate::LanguageId;

type TestResult = Result<(), Box<dyn Error>>;

fn find<'a>(snippets: &'a [Snippet], name: &str) -> Option<&'a Snippet> {
    snippets.iter().find(|snippet| snippet.name == name)
}

#[test]
fn jsonc_comments_and_trailing_commas_are_removed() -> TestResult {
    let text = r#"{
        // line comment
        "a": "x // not a comment", /* block
        comment */ "b": ["/* kept */", "q\"uote",],
    }"#;
    let value: serde_json::Value = serde_json::from_str(&jsonc_to_json(text))?;
    assert_eq!(
        value.get("a").and_then(|v| v.as_str()),
        Some("x // not a comment")
    );
    let list = value.get("b").and_then(|v| v.as_array());
    let items: Option<Vec<&str>> =
        list.map(|items| items.iter().filter_map(|v| v.as_str()).collect());
    assert_eq!(items, Some(vec!["/* kept */", "q\"uote"]));
    assert_eq!(jsonc_to_json("{\"a\": \"1,}\"}"), "{\"a\": \"1,}\"}");
    Ok(())
}

#[test]
fn parses_language_file_with_string_and_array_fields() {
    let text = r#"{
        "Main": { "prefix": "main", "body": ["fn main() {", "\t$0", "}"], "description": "Main fn" },
        "Two": { "prefix": ["a", "b"], "body": "x", "scope": "python" },
        "NoPrefix": { "body": "y" },
    }"#;
    let load = parse_language_snippet_file(Path::new("rust.json"), text, SnippetSource::User);
    assert!(load.errors.is_empty(), "{:?}", load.errors);
    let main = find(&load.snippets, "Main");
    assert_eq!(main.map(|s| s.body.as_str()), Some("fn main() {\n\t$0\n}"));
    assert_eq!(main.and_then(|s| s.description.as_deref()), Some("Main fn"));
    let two = find(&load.snippets, "Two");
    assert_eq!(
        two.map(|s| s.prefixes.clone()),
        Some(vec!["a".into(), "b".into()])
    );
    // Language files ignore `scope`.
    assert!(two.is_some_and(|s| s.applies_to(LanguageId::Rust)));
    assert!(two.is_some_and(|s| !s.applies_to(LanguageId::Python)));
    assert_eq!(
        find(&load.snippets, "NoPrefix").map(|s| s.prefixes.len()),
        Some(0)
    );
}

#[test]
fn global_file_uses_scope() {
    let text = r#"{
        "Everywhere": { "prefix": "e", "body": "e" },
        "React": { "prefix": "r", "body": "r", "scope": "typescriptreact, javascriptreact" },
        "Unknown": { "prefix": "u", "body": "u", "scope": "cobol" },
    }"#;
    let load = parse_global_snippet_file(Path::new("x.code-snippets"), text, SnippetSource::User);
    let everywhere = find(&load.snippets, "Everywhere");
    assert_eq!(
        everywhere.map(|s| &s.scope),
        Some(&SnippetScope::AllLanguages)
    );
    let react = find(&load.snippets, "React");
    assert!(react.is_some_and(|s| s.applies_to(LanguageId::Tsx) && s.applies_to(LanguageId::Jsx)));
    assert!(react.is_some_and(|s| !s.applies_to(LanguageId::Rust)));
    let unknown = find(&load.snippets, "Unknown");
    assert_eq!(
        unknown.map(|s| &s.scope),
        Some(&SnippetScope::Languages(Vec::new()))
    );
}

#[test]
fn invalid_entries_are_reported_and_valid_ones_still_load() {
    let text = r#"{
        "Good": { "prefix": "g", "body": "g" },
        "NotObject": 3,
        "BadPrefix": { "prefix": 1, "body": "x" },
        "NoBody": { "prefix": "n" },
        "BadBody": { "prefix": "b", "body": [1] },
        "BadDescription": { "body": "x", "description": [] },
        "BadScope": { "body": "x", "scope": 2 }
    }"#;
    let load = parse_global_snippet_file(Path::new("x.code-snippets"), text, SnippetSource::User);
    assert_eq!(load.snippets.len(), 1);
    let mut problems: Vec<(String, EntryProblem)> = load
        .errors
        .iter()
        .filter_map(|error| match error {
            SnippetError::InvalidEntry { name, problem, .. } => Some((name.clone(), *problem)),
            _ => None,
        })
        .collect();
    problems.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        problems,
        vec![
            ("BadBody".into(), EntryProblem::InvalidBody),
            ("BadDescription".into(), EntryProblem::InvalidDescription),
            ("BadPrefix".into(), EntryProblem::InvalidPrefix),
            ("BadScope".into(), EntryProblem::InvalidScope),
            ("NoBody".into(), EntryProblem::MissingBody),
            ("NotObject".into(), EntryProblem::NotAnObject),
        ]
    );
}

#[test]
fn whole_file_errors_are_typed() {
    let path = Path::new("x.code-snippets");
    let broken = parse_global_snippet_file(path, "{ \"a\": ", SnippetSource::User);
    assert!(matches!(
        broken.errors.as_slice(),
        [SnippetError::InvalidJson { .. }]
    ));
    let array = parse_global_snippet_file(path, "[]", SnippetSource::User);
    assert!(matches!(
        array.errors.as_slice(),
        [SnippetError::NotAnObject { .. }]
    ));
    let unknown = parse_language_snippet_file(Path::new("cobol.json"), "{}", SnippetSource::User);
    assert!(matches!(
        unknown.errors.as_slice(),
        [SnippetError::UnknownLanguage { language, .. }] if language == "cobol"
    ));
}

#[test]
fn vscode_ids_map_to_languages() {
    let cases = [
        ("typescriptreact", LanguageId::Tsx),
        ("javascriptreact", LanguageId::Jsx),
        ("shellscript", LanguageId::Shell),
        ("zsh", LanguageId::Shell),
        ("fish", LanguageId::Fish),
        ("blood", LanguageId::Blood),
        ("cpp", LanguageId::Cpp),
        ("csharp", LanguageId::CSharp),
        ("jsonc", LanguageId::Json),
        ("terraform", LanguageId::Hcl),
        ("makefile", LanguageId::Make),
        (" Rust ", LanguageId::Rust),
        ("plaintext", LanguageId::PlainText),
    ];
    for (id, expected) in cases {
        assert_eq!(LanguageId::from_vscode_id(id), Some(expected), "id={id}");
    }
    assert_eq!(LanguageId::from_vscode_id("cobol"), None);
    assert_eq!(
        parse_scope("rust,cpp,,cobol,rust"),
        vec![LanguageId::Rust, LanguageId::Cpp]
    );
}

#[test]
fn loads_user_and_project_directories() -> TestResult {
    let user = tempfile::tempdir()?;
    fs::write(
        user.path().join("rust.json"),
        r#"{"A": {"prefix": "a", "body": "a"}}"#,
    )?;
    fs::write(
        user.path().join("all.code-snippets"),
        r#"{"B": {"prefix": "b", "body": "b"}}"#,
    )?;
    fs::write(user.path().join("notes.txt"), "ignored")?;
    fs::write(user.path().join("broken.code-snippets"), "{")?;
    let user_load = load_user_snippets(user.path());
    assert_eq!(user_load.snippets.len(), 2);
    assert_eq!(user_load.errors.len(), 1);

    let project = tempfile::tempdir()?;
    let vscode = project.path().join(".vscode");
    fs::create_dir(&vscode)?;
    fs::write(
        vscode.join("p.code-snippets"),
        r#"{"C": {"prefix": "c", "body": "c"}}"#,
    )?;
    // Language files are only read from the user directory.
    fs::write(
        vscode.join("rust.json"),
        r#"{"D": {"prefix": "d", "body": "d"}}"#,
    )?;
    let project_load = load_project_snippets(project.path());
    assert_eq!(project_load.snippets.len(), 1);
    assert_eq!(
        project_load.snippets.first().map(|s| s.source),
        Some(SnippetSource::Project)
    );

    let missing = load_project_snippets(&project.path().join("missing"));
    assert!(missing.snippets.is_empty() && missing.errors.is_empty());
    Ok(())
}

#[test]
fn project_snippets_win_with_same_name_and_prefix() {
    let path = Path::new("x.code-snippets");
    let user = parse_global_snippet_file(
        path,
        r#"{"Log": {"prefix": "log", "body": "user"}, "Other": {"prefix": "o", "body": "o"},
            "Log2": {"prefix": "log", "body": "user2"}}"#,
        SnippetSource::User,
    );
    let project = parse_global_snippet_file(
        path,
        r#"{"Log": {"prefix": "log", "body": "project"}, "Log2": {"prefix": "lg", "body": "p2"}}"#,
        SnippetSource::Project,
    );
    let merged = merge_snippets(project.snippets, user.snippets);
    let sources: Vec<SnippetSource> = merged.iter().map(|s| s.source).collect();
    assert_eq!(sources.first(), Some(&SnippetSource::Project));
    assert_eq!(sources.get(1), Some(&SnippetSource::Project));
    let mut bodies: Vec<(&str, &str)> = merged
        .iter()
        .map(|s| (s.name.as_str(), s.body.as_str()))
        .collect();
    bodies.sort_unstable();
    assert_eq!(
        bodies,
        vec![
            ("Log", "project"),
            ("Log2", "p2"),
            ("Log2", "user2"),
            ("Other", "o"),
        ]
    );
}

#[test]
fn ensure_user_snippet_file_creates_once_and_keeps_content() -> TestResult {
    let dir = tempfile::tempdir()?;
    let snippets_dir = dir.path().join("snippets");
    let path = ensure_user_snippet_file(&snippets_dir, LanguageId::Rust)?;
    assert_eq!(path, snippets_dir.join("rust.json"));
    assert_eq!(fs::read_to_string(&path)?, EMPTY_SNIPPET_FILE);
    fs::write(&path, "{\"A\": {\"prefix\": \"a\", \"body\": \"b\"}}")?;
    let again = ensure_user_snippet_file(&snippets_dir, LanguageId::Rust)?;
    assert_eq!(again, path);
    assert!(fs::read_to_string(&path)?.contains("prefix"));
    Ok(())
}
