//! Navigation and decorations of language tools against a real session process
//! (`tests/support/fake_language.rs`).
#![cfg(unix)]
#![expect(
    clippy::single_range_in_vec_init,
    reason = "locations are ranges; a file can have one"
)]

#[path = "support/extraction.rs"]
mod extraction;

use std::error::Error;
use std::sync::Arc;
use std::time::{Duration, Instant};

use creso_core::Rope;
use creso_extension_api::language::{DecorationItems, TextScope};
use creso_extensions::ExtensionError;
use creso_extensions::language_tools::{
    Asked, DocumentInfo, LanguageToolContribution, LanguageTools, Navigation, PositionRequest,
    group_by_file,
};
use creso_extensions::session::{SessionProgram, SessionRegistry};

type TestResult = Result<(), Box<dyn Error>>;

fn tools(
    registry: &Arc<SessionRegistry>,
    navigation: bool,
) -> Result<LanguageTools, Box<dyn Error>> {
    extraction::isolate()?;
    let bytes = std::fs::read(env!("CARGO_BIN_EXE_creso-fake-language-extension"))?;
    let tools = LanguageTools::new(
        5,
        "test.nav",
        SessionProgram::from_binary(bytes),
        &[LanguageToolContribution {
            id: "words".into(),
            files: vec!["txt".into()],
            text: TextScope::Full,
            completion: false,
            trigger_characters: Vec::new(),
            formatting: false,
            colors: false,
            definition: navigation,
            references: navigation,
            rename: navigation,
            decorations: true,
        }],
        Arc::clone(registry),
    )?;
    tools.set_decorations(true);
    Ok(tools)
}

fn info(path: &str) -> DocumentInfo {
    DocumentInfo {
        path: path.into(),
        language: "plain".into(),
        project: None,
    }
}

const fn at(offset: usize) -> PositionRequest {
    PositionRequest {
        document: 1,
        revision: 1,
        offset,
    }
}

#[test]
fn definitions_and_references_come_with_their_origin() -> TestResult {
    let registry = Arc::new(SessionRegistry::default());
    let tools = tools(&registry, true)?;
    let text = Rope::from("alpha beta alpha");
    tools.open(1, "words", &info("/a.txt"), 1, &text, None)?;
    assert!(tools.offers(1, Navigation::Definition));
    assert!(tools.offers_rename(1));

    let definition = tools
        .ask_locations(Navigation::Definition, &at(12), &text)
        .and_then(Asked::wait)?
        .ok_or("a definition")?;
    assert_eq!(definition.origin, Some(11..16));
    assert_eq!(definition.items.len(), 1);
    assert_eq!(
        definition.items.first().map(|item| item.range.clone()),
        Some(0..5)
    );

    let references = tools
        .ask_locations(Navigation::References, &at(0), &text)
        .and_then(Asked::wait)?
        .ok_or("references")?;
    let groups = group_by_file(references.items);
    assert_eq!(
        groups,
        vec![
            ("/a.txt".to_owned(), vec![0..5, 11..16]),
            ("/other.txt".to_owned(), vec![0..5]),
        ]
    );
    Ok(())
}

#[test]
fn definitions_give_up_after_their_budget_and_empty_answers_are_none() -> TestResult {
    let registry = Arc::new(SessionRegistry::default());
    let tools = tools(&registry, true)?;
    let text = Rope::from("slow none");
    tools.open(1, "words", &info("/a.txt"), 1, &text, None)?;
    assert_eq!(
        tools
            .ask_locations(Navigation::Definition, &at(6), &text)
            .and_then(Asked::wait)?,
        None
    );
    let started = Instant::now();
    let slow = tools
        .ask_locations(Navigation::Definition, &at(1), &text)
        .and_then(Asked::wait);
    assert!(matches!(slow, Err(ExtensionError::Timeout)), "{slow:?}");
    assert!(started.elapsed() < Duration::from_millis(2_500));
    // A cancelled request stops waiting at once.
    let started = Instant::now();
    assert!(
        tools
            .ask_locations(Navigation::References, &at(1), &text)
            .and_then(|asked| asked.wait_while(|| false))
            .is_err()
    );
    assert!(started.elapsed() < Duration::from_millis(1_000));
    Ok(())
}

#[test]
fn renames_carry_the_document_revision_and_extension_errors() -> TestResult {
    let registry = Arc::new(SessionRegistry::default());
    let tools = tools(&registry, true)?;
    let text = Rope::from("old x old");
    tools.open(1, "words", &info("/a.txt"), 1, &text, None)?;
    let edit = tools
        .ask_rename(&at(0), "new")
        .and_then(Asked::wait)?
        .ok_or("an edit")?;
    let first = edit.files.first().ok_or("the open file")?;
    assert_eq!(first.path, "/a.txt");
    assert_eq!(first.revision, Some(1));
    assert_eq!(first.edits.len(), 2);
    assert_eq!(edit.files.get(1).map(|file| file.revision), Some(None));
    let failed = tools.ask_rename(&at(0), "bad").and_then(Asked::wait);
    assert!(
        matches!(&failed, Err(error) if error.to_string().contains("cannot rename here")),
        "{failed:?}"
    );
    assert!(
        tools
            .ask_rename(&at(0), "two\nlines")
            .and_then(Asked::wait)
            .is_err()
    );
    Ok(())
}

#[test]
fn tools_without_navigation_are_not_asked() -> TestResult {
    let registry = Arc::new(SessionRegistry::default());
    let tools = tools(&registry, false)?;
    let text = Rope::from("alpha");
    tools.open(1, "words", &info("/a.txt"), 1, &text, None)?;
    assert!(!tools.offers(1, Navigation::References));
    assert!(
        tools
            .ask_locations(Navigation::Definition, &at(0), &text)
            .and_then(Asked::wait)
            .is_err()
    );
    assert!(tools.ask_rename(&at(0), "x").and_then(Asked::wait).is_err());
    Ok(())
}

#[test]
fn reports_carry_decorations_unless_the_set_is_hidden() -> TestResult {
    let registry = Arc::new(SessionRegistry::default());
    let tools = tools(&registry, false)?;
    let text = Rope::from("a\nTODO b\nc TODO");
    let report = tools.open(1, "words", &info("/a.txt"), 1, &text, None)?;
    let sets = report.decorations.ok_or("decorations")?;
    let lines: Vec<usize> = sets
        .iter()
        .flat_map(|set| match &set.items {
            DecorationItems::Gutter(marks) => marks.iter().map(|mark| mark.line).collect(),
            _ => Vec::new(),
        })
        .collect();
    assert_eq!(lines, [1, 2]);
    tools.close(1);
    tools.set_hidden_decorations(vec!["todo".into()]);
    let hidden = tools.open(2, "words", &info("/b.txt"), 1, &text, None)?;
    assert_eq!(hidden.decorations, None);
    Ok(())
}
