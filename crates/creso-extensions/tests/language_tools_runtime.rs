//! Language tools against a real session process (`tests/support/fake_language.rs`).
#![cfg(unix)]

#[path = "support/extraction.rs"]
mod extraction;

use std::error::Error;
use std::sync::Arc;

use creso_core::Rope;
use creso_extension_api::language::{Report, TextScope};
use creso_extensions::ExtensionError;
use creso_extensions::editors::TextDelta;
use creso_extensions::language_tools::{
    DocumentInfo, LanguageToolContribution, LanguageTools, PendingChanges, ToolMatch,
};
use creso_extensions::session::{SessionProgram, SessionRegistry};

type TestResult = Result<(), Box<dyn Error>>;

fn tools(registry: &Arc<SessionRegistry>) -> Result<LanguageTools, Box<dyn Error>> {
    extraction::isolate()?;
    let bytes = std::fs::read(env!("CARGO_BIN_EXE_creso-fake-language-extension"))?;
    Ok(LanguageTools::new(
        3,
        "test.lint",
        SessionProgram::from_binary(bytes),
        &[LanguageToolContribution {
            id: "todo".into(),
            files: vec!["txt".into(), "language:markdown".into()],
            text: TextScope::Full,
        }],
        Arc::clone(registry),
    )?)
}

fn info(path: &str) -> DocumentInfo {
    DocumentInfo {
        path: path.into(),
        language: "plain".into(),
    }
}

fn starts(report: &Report) -> Vec<usize> {
    report
        .diagnostics
        .iter()
        .flatten()
        .map(|item| item.range.start)
        .collect()
}

#[test]
fn the_session_lives_from_the_first_open_file_to_the_last_close() -> TestResult {
    let registry = Arc::new(SessionRegistry::default());
    let tools = tools(&registry)?;
    assert_eq!(
        tools.tool_for("notes.TXT", "plain"),
        Some(ToolMatch {
            tool: "todo".into(),
            scope: TextScope::Full
        })
    );
    assert_eq!(tools.tool_for("main.rs", "rust"), None);
    assert_eq!(registry.running(), 0);

    let first = tools.open(
        1,
        "todo",
        &info("/a.txt"),
        1,
        &Rope::from("TODO x TODO"),
        None,
    )?;
    assert_eq!(starts(&first), [0, 7]);
    assert_eq!(registry.running(), 1);
    let second = tools.open(2, "todo", &info("/b.txt"), 1, &Rope::from("done"), None)?;
    assert_eq!(starts(&second), Vec::<usize>::new());
    assert_eq!(tools.open_documents(), 2);

    tools.close(1);
    assert!(tools.is_running());
    tools.close(2);
    assert!(!tools.is_running());
    assert_eq!(tools.open_documents(), 0);
    assert_eq!(registry.running(), 0);

    // The next file starts a new process.
    tools.open(3, "todo", &info("/c.txt"), 1, &Rope::from("x"), None)?;
    assert!(tools.is_running());
    tools.stop();
    assert!(!tools.is_running());
    assert_eq!(tools.open_documents(), 0);
    Ok(())
}

#[test]
fn changes_reach_the_extension_in_order_with_their_revision() -> TestResult {
    let registry = Arc::new(SessionRegistry::default());
    let tools = tools(&registry)?;
    let mut text = String::from("one TODO");
    tools.open(
        1,
        "todo",
        &info("/a.txt"),
        1,
        &Rope::from(text.as_str()),
        None,
    )?;

    let mut pending = PendingChanges::default();
    for (range, inserted) in [(0..0, "TODO "), (13..13, " and TODO")] {
        text.replace_range(range.clone(), inserted);
        pending.push(TextDelta {
            new_end: range.start + inserted.len(),
            range,
            after: Rope::from(text.as_str()),
        });
    }
    let update = pending.take(2, Rope::from(text.as_str()), None);
    let report = tools.change(1, &update)?;
    assert_eq!(text, "TODO one TODO and TODO");
    assert_eq!(starts(&report), [0, 9, 18]);

    let hover = tools.hover(1, 2, 4)?;
    assert_eq!(hover.map(|hover| hover.text), Some("offset 4".into()));
    assert!(tools.answers_hover());
    let saved = tools.saved(1, 2, "/a.txt", &Rope::from(text.as_str()))?;
    assert_eq!(saved, Report::default());
    // Unknown documents and tools fail without touching the session.
    assert!(tools.change(9, &update).is_err());
    assert!(
        tools
            .open(4, "nope", &info("/d.txt"), 1, &Rope::new(), None)
            .is_err()
    );
    Ok(())
}

#[test]
fn a_crashed_tool_stays_stopped_until_it_is_enabled_again() -> TestResult {
    let registry = Arc::new(SessionRegistry::default());
    let tools = tools(&registry)?;
    tools.open(1, "todo", &info("/a.txt"), 1, &Rope::from("x"), None)?;
    let crash = tools.open(2, "todo", &info("/crash.txt"), 1, &Rope::from("x"), None);
    assert!(crash.is_err());
    assert_eq!(tools.open_documents(), 1);
    assert!(matches!(
        tools.open(3, "todo", &info("/b.txt"), 1, &Rope::from("x"), None),
        Err(ExtensionError::Stopped)
    ));
    // Disabling and enabling the extension clears the failure.
    tools.stop();
    registry.stop_extension("test.lint");
    tools.open(4, "todo", &info("/b.txt"), 1, &Rope::from("x"), None)?;
    assert!(tools.is_running());
    Ok(())
}
