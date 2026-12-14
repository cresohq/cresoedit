//! Language tools against a real session process (`tests/support/fake_language.rs`).
#![cfg(unix)]

#[path = "support/extraction.rs"]
mod extraction;

use std::error::Error;
use std::sync::Arc;

use creso_core::Rope;
use std::time::{Duration, Instant};

use creso_extension_api::language::{
    CompleteParams, FormatColorParams, FormatParams, Report, TextScope,
};
use creso_extensions::ExtensionError;
use creso_extensions::editors::TextDelta;
use creso_extensions::language_tools::{
    CompletionRequest, DocumentInfo, FormatRequest, LanguageToolContribution, LanguageTools,
    PendingChanges, ToolMatch, cursor_line,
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
        &[
            LanguageToolContribution {
                id: "todo".into(),
                files: vec!["txt".into(), "language:markdown".into()],
                text: TextScope::Full,
                completion: true,
                trigger_characters: vec![".".into()],
                formatting: true,
                colors: false,
                definition: false,
                references: false,
                rename: false,
                decorations: false,
            },
            LanguageToolContribution {
                id: "colors".into(),
                files: vec!["css".into()],
                text: TextScope::Full,
                // Ignored for a color tool: it only sees files the color allowlist allows.
                completion: true,
                trigger_characters: Vec::new(),
                formatting: true,
                colors: true,
                definition: false,
                references: false,
                rename: false,
                decorations: false,
            },
        ],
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

fn completion(path: &str, document: Option<u64>, text: &Rope) -> CompletionRequest {
    let offset = text.len();
    let (line_start, line) = cursor_line(text, offset);
    CompletionRequest {
        document,
        revision: 1,
        params: CompleteParams {
            tool: "todo".into(),
            path: path.into(),
            language: "plain".into(),
            offset,
            length: text.len(),
            line_start,
            line,
            trigger: None,
        },
    }
}

#[test]
fn completions_come_with_and_without_an_open_document() -> TestResult {
    let registry = Arc::new(SessionRegistry::default());
    let tools = tools(&registry)?;
    assert_eq!(
        tools
            .completion_tool("a.txt", "plain")
            .map(|tool| tool.id.as_str()),
        Some("todo")
    );
    assert!(tools.formatting_tool("a.rs", "rust").is_none());
    let text = Rope::from("one\nTO");
    // Without an open document the session starts and stays up.
    let items = tools.complete(&completion("/a.txt", None, &text), &text, || true)?;
    let labels: Vec<_> = items.iter().map(|item| item.label.as_str()).collect();
    assert_eq!(labels, ["TODO"]);
    assert_eq!(items.first().and_then(|item| item.cursor), Some(5));
    assert!(tools.is_running());
    tools.open(1, "todo", &info("/a.txt"), 1, &text, None)?;
    let items = tools.complete(&completion("/a.txt", Some(1), &text), &text, || true)?;
    assert_eq!(items.len(), 1);
    tools.close(1);
    // Kept alive for later requests.
    assert!(tools.is_running());
    tools.stop();
    assert!(!tools.is_running());
    Ok(())
}

#[test]
fn slow_and_cancelled_completions_give_up_quickly() -> TestResult {
    let registry = Arc::new(SessionRegistry::default());
    let tools = tools(&registry)?;
    let text = Rope::from("TO");
    // Start the session first: under a loaded test run, spawning the process alone can take
    // longer than the bounds below, which only measure the completion requests.
    tools.complete(&completion("/a.txt", None, &text), &text, || true)?;
    let started = Instant::now();
    let slow = tools.complete(&completion("/slow.txt", None, &text), &text, || true);
    assert!(matches!(slow, Err(ExtensionError::Timeout)));
    assert!(started.elapsed() < Duration::from_millis(900));
    let started = Instant::now();
    let cancelled = tools.complete(&completion("/slow.txt", None, &text), &text, || false);
    assert!(matches!(cancelled, Err(ExtensionError::Cancelled)));
    assert!(started.elapsed() < Duration::from_millis(250));
    // The session still answers once it finished the abandoned requests (about 2 s of work).
    let deadline = Instant::now() + Duration::from_secs(10);
    let items = loop {
        match tools.complete(&completion("/a.txt", None, &text), &text, || true) {
            Ok(items) => break items,
            Err(ExtensionError::Timeout) if Instant::now() < deadline => {}
            Err(error) => return Err(error.into()),
        }
    };
    assert_eq!(items.len(), 1);
    Ok(())
}

#[test]
fn formatting_returns_the_new_text_or_nothing() -> TestResult {
    let registry = Arc::new(SessionRegistry::default());
    let tools = tools(&registry)?;
    let request = |text: &str| FormatRequest {
        document: None,
        revision: 4,
        params: FormatParams {
            tool: "todo".into(),
            path: "/a.txt".into(),
            language: "plain".into(),
            text: text.into(),
            tab_size: 4,
            hard_tabs: false,
        },
        deadline: Duration::from_secs(5),
    };
    assert_eq!(tools.format(&request("a  \nb\t"))?, Some("a\nb".into()));
    assert_eq!(tools.format(&request("a\nb"))?, None);
    Ok(())
}

#[test]
fn color_tools_report_colors_and_format_picked_ones() -> TestResult {
    let registry = Arc::new(SessionRegistry::default());
    let tools = tools(&registry)?;
    assert!(tools.has_color_tools());
    // Color tools follow files of their own: never as the problem tool.
    assert_eq!(tools.tool_for("site.css", "css"), None);
    assert!(tools.completion_tool("site.css", "css").is_none());
    assert!(tools.formatting_tool("site.css", "css").is_none());
    let found = tools
        .color_tool_for("site.css", "css")
        .ok_or("expected the color tool")?;
    assert_eq!(found.tool, "colors");
    assert_eq!(tools.color_tool_for("notes.txt", "plain"), None);

    let text = Rope::from("a { color: #abc; } b { color: #bad; }");
    let report = tools.open(1, "colors", &info("/site.css"), 1, &text, None)?;
    let colors = report.colors.ok_or("expected colors")?;
    let ranges: Vec<_> = colors.iter().map(|color| color.range.clone()).collect();
    assert_eq!(ranges, [11..15, 30..34]);

    let format = |literal: &str| {
        tools.format_color(
            1,
            1,
            &FormatColorParams {
                tool: "colors".into(),
                literal: literal.into(),
                rgba: [1, 2, 3, 255],
            },
        )
    };
    assert_eq!(format("#abc")?.as_deref(), Some("#010203"));
    assert_eq!(format("plain")?, None);
    assert!(matches!(
        format("#bad"),
        Err(ExtensionError::InvalidResponse)
    ));
    tools.close(1);
    assert!(matches!(format("#abc"), Err(ExtensionError::Provider(_))));
    Ok(())
}
