use std::io;

use creso_core::LanguageId;
use creso_core::formatter::FormatError;

use super::{
    FormatMessage, FormatProblem, FormatResult, FormatTrigger, SaveFormatNotes, ToolProblem,
    check_formatter, merge_trigger, plan_outcome, saved_message,
};

const SAVE: FormatTrigger = FormatTrigger::Save { close_after: false };
const SAVE_CLOSE: FormatTrigger = FormatTrigger::Save { close_after: true };
const MISSING_RUSTFMT: FormatProblem = FormatProblem::Tool {
    tool: "rustfmt",
    kind: ToolProblem::Missing,
};

#[test]
fn saves_use_a_shorter_timeout_than_format_document() {
    assert!(SAVE.timeout() < FormatTrigger::Manual.timeout());
    assert_eq!(SAVE.timeout(), SAVE_CLOSE.timeout());
}

#[test]
fn a_save_during_a_running_format_saves_afterwards() {
    use FormatTrigger::Manual;
    assert_eq!(merge_trigger(Manual, Manual), Manual);
    assert_eq!(merge_trigger(Manual, SAVE), SAVE);
    assert_eq!(merge_trigger(SAVE, Manual), SAVE);
    assert_eq!(merge_trigger(SAVE, SAVE_CLOSE), SAVE_CLOSE);
    assert_eq!(merge_trigger(SAVE_CLOSE, SAVE), SAVE_CLOSE);
}

#[test]
fn checks_formatter_support_before_the_addon() {
    assert_eq!(check_formatter(LanguageId::Rust, true), Ok("rustfmt"));
    assert_eq!(
        check_formatter(LanguageId::Rust, false),
        Err(FormatProblem::AddonMissing("Rust"))
    );
    assert_eq!(
        check_formatter(LanguageId::Sql, false),
        Err(FormatProblem::Unsupported("SQL"))
    );
}

#[test]
fn maps_formatter_errors_to_problems() {
    let cases = [
        (FormatError::MissingTool("rustfmt"), ToolProblem::Missing),
        (FormatError::Timeout("rustfmt"), ToolProblem::Timeout),
        (
            FormatError::Failed {
                tool: "rustfmt",
                message: "expected `;`".to_owned(),
            },
            ToolProblem::Failed,
        ),
        (FormatError::Io(io::Error::other("disk")), ToolProblem::Io),
    ];
    for (error, kind) in cases {
        assert_eq!(
            FormatProblem::from_error(&error, "rustfmt"),
            FormatProblem::Tool {
                tool: "rustfmt",
                kind
            }
        );
    }
    assert_eq!(
        FormatProblem::from_error(&FormatError::Unsupported("SQL"), "rustfmt"),
        FormatProblem::Unsupported("SQL")
    );
}

#[test]
fn save_notes_are_short() {
    let notes = [
        (FormatProblem::Unsupported("SQL"), "no formatter for SQL"),
        (
            FormatProblem::AddonMissing("Rust"),
            "install Rust from Settings → Languages",
        ),
        (MISSING_RUSTFMT, "rustfmt not found"),
        (
            FormatProblem::Tool {
                tool: "biome",
                kind: ToolProblem::Timeout,
            },
            "biome timed out",
        ),
        (
            FormatProblem::Tool {
                tool: "ruff",
                kind: ToolProblem::Failed,
            },
            "ruff reported an error",
        ),
        (
            FormatProblem::Tool {
                tool: "gofmt",
                kind: ToolProblem::Io,
            },
            "gofmt could not run",
        ),
    ];
    for (problem, note) in notes {
        assert_eq!(problem.save_note(), note);
    }
}

#[test]
fn format_on_save_always_saves_and_applies_only_fresh_edits() {
    for (result, apply) in [
        (FormatResult::Edit, true),
        (FormatResult::AlreadyFormatted, false),
        (FormatResult::BufferChanged, false),
        (FormatResult::Failed(MISSING_RUSTFMT), false),
    ] {
        for active in [true, false] {
            let outcome = plan_outcome(SAVE_CLOSE, result, active);
            assert_eq!(outcome.apply_edit, apply);
            assert_eq!(outcome.save, Some(true));
            assert_eq!(outcome.message, FormatMessage::None);
        }
    }
    let failed = plan_outcome(SAVE, FormatResult::Failed(MISSING_RUSTFMT), true);
    assert_eq!(failed.save, Some(false));
    assert_eq!(failed.save_problem, Some(MISSING_RUSTFMT));
    assert_eq!(
        plan_outcome(SAVE, FormatResult::Edit, true).save_problem,
        None
    );
}

#[test]
fn format_document_reports_only_on_the_active_document() {
    let manual = |result| plan_outcome(FormatTrigger::Manual, result, true);
    let info = |text: &str| FormatMessage::Info(text.to_owned());
    assert_eq!(
        manual(FormatResult::Edit).message,
        info("Formatted document")
    );
    assert!(manual(FormatResult::Edit).apply_edit);
    assert_eq!(
        manual(FormatResult::AlreadyFormatted).message,
        info("Document is already formatted")
    );
    assert_eq!(
        manual(FormatResult::BufferChanged).message,
        info("Formatting skipped because the document changed.")
    );
    assert_eq!(
        manual(FormatResult::Failed(FormatProblem::AddonMissing("Rust"))).message,
        info("Install Rust from Settings → Languages to format this file")
    );
    assert_eq!(
        manual(FormatResult::Failed(MISSING_RUSTFMT)).message,
        FormatMessage::Error
    );
    for result in [FormatResult::Edit, FormatResult::Failed(MISSING_RUSTFMT)] {
        let outcome = plan_outcome(FormatTrigger::Manual, result, false);
        assert_eq!(outcome.message, FormatMessage::None);
        assert_eq!(outcome.save, None);
        assert_eq!(outcome.save_problem, None);
    }
}

#[test]
fn notes_once_per_tool_until_formatting_succeeds() {
    let mut notes = SaveFormatNotes::default();
    let failed = FormatResult::Failed(MISSING_RUSTFMT);

    notes.record(failed);
    assert_eq!(notes.take_pending().as_deref(), Some("rustfmt not found"));
    notes.record(failed);
    assert_eq!(notes.take_pending(), None, "same tool");

    notes.record(FormatResult::Failed(FormatProblem::Unsupported("SQL")));
    assert!(notes.take_pending().is_some(), "another reason");

    notes.record(FormatResult::BufferChanged);
    notes.record(failed);
    assert_eq!(notes.take_pending(), None, "a skipped format is no success");

    notes.record(FormatResult::AlreadyFormatted);
    notes.record(failed);
    assert!(
        notes.take_pending().is_some(),
        "shown again after a success"
    );
}

#[test]
fn save_status_mentions_skipped_formatting() {
    assert_eq!(saved_message("main.rs", None), "Saved: main.rs");
    assert_eq!(
        saved_message("main.rs", Some("rustfmt not found")),
        "Saved main.rs without formatting: rustfmt not found"
    );
}
