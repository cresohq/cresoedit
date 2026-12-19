use std::io;

use creso_core::LanguageId;
use creso_core::formatter::{FormatError, ProjectCode};

use super::{
    FormatMessage, FormatProblem, FormatResult, FormatTrigger, InstallPrompt, SaveFormatNotes,
    SaveNote, ToolProblem, asks_about_local_tool, check_formatter, install_prompt,
    language_extension_filter, language_missing_message, merge_trigger, plan_outcome,
    saved_message,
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
        Err(FormatProblem::AddonMissing(LanguageId::Rust))
    );
    assert_eq!(
        check_formatter(LanguageId::Sql, false),
        Err(FormatProblem::Unsupported("SQL"))
    );
}

#[test]
fn missing_language_hint_points_to_the_extensions_languages_list() {
    assert_eq!(
        language_missing_message(LanguageId::Rust),
        "Install Rust from Extensions → Languages to format this file"
    );
    // Format Document and the format-on-save note name the same place.
    let note = FormatProblem::AddonMissing(LanguageId::Rust).save_note();
    assert!(note.contains("Extensions → Languages"), "{note}");
    assert!(!note.contains("Settings"), "{note}");
    assert_eq!(
        language_extension_filter(LanguageId::Rust),
        "type:language id:rust"
    );
    assert_eq!(
        language_extension_filter(LanguageId::Tsx),
        "type:language id:typescript"
    );
    assert_eq!(
        language_extension_filter(LanguageId::PlainText),
        "type:language"
    );
    let inactive = plan_outcome(
        FormatTrigger::Manual,
        FormatResult::Failed(FormatProblem::AddonMissing(LanguageId::Rust)),
        false,
    );
    assert_eq!(inactive.message, FormatMessage::None);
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
            FormatProblem::AddonMissing(LanguageId::Rust),
            "install Rust from Extensions → Languages",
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
        (FormatResult::Edit("rustfmt"), true),
        (FormatResult::AlreadyFormatted("rustfmt"), false),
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
}

#[test]
fn format_document_reports_only_on_the_active_document() {
    let manual = |result| plan_outcome(FormatTrigger::Manual, result, true);
    let info = |text: &str| FormatMessage::Info(text.to_owned());
    assert_eq!(
        manual(FormatResult::Edit("prettier")).message,
        info("Formatted with prettier")
    );
    assert!(manual(FormatResult::Edit("rustfmt")).apply_edit);
    assert_eq!(
        manual(FormatResult::AlreadyFormatted("rustfmt")).message,
        info("Document is already formatted (rustfmt)")
    );
    assert_eq!(
        manual(FormatResult::BufferChanged).message,
        info("Formatting skipped because the document changed.")
    );
    assert_eq!(
        manual(FormatResult::Failed(FormatProblem::AddonMissing(
            LanguageId::Rust
        )))
        .message,
        FormatMessage::LanguageMissing(LanguageId::Rust)
    );
    assert_eq!(
        manual(FormatResult::Failed(MISSING_RUSTFMT)).message,
        FormatMessage::Error
    );
    assert_eq!(
        manual(FormatResult::Failed(FormatProblem::Choose("Python"))).message,
        info("Several extensions format Python: pick one in Settings → Editor → Formatters")
    );
    assert_eq!(
        FormatProblem::Choose("Python").save_note(),
        "pick a Python formatter in Settings → Editor → Formatters"
    );
    for result in [
        FormatResult::Edit("rustfmt"),
        FormatResult::Failed(MISSING_RUSTFMT),
    ] {
        let outcome = plan_outcome(FormatTrigger::Manual, result, false);
        assert_eq!(outcome.message, FormatMessage::None);
        assert_eq!(outcome.save, None);
    }
}

#[test]
fn notes_once_per_tool_until_formatting_succeeds() {
    let mut notes = SaveFormatNotes::default();
    let failed = FormatResult::Failed(MISSING_RUSTFMT);

    notes.record(failed);
    assert_eq!(
        notes.take_pending(),
        Some(SaveNote::Skipped("rustfmt not found".to_owned()))
    );
    notes.record(failed);
    assert_eq!(notes.take_pending(), None, "same tool");

    notes.record(FormatResult::Failed(FormatProblem::Unsupported("SQL")));
    assert!(notes.take_pending().is_some(), "another reason");

    notes.record(FormatResult::BufferChanged);
    notes.record(failed);
    assert_eq!(notes.take_pending(), None, "a skipped format is no success");

    notes.record(FormatResult::AlreadyFormatted("rustfmt"));
    notes.record(failed);
    assert!(
        notes.take_pending().is_some(),
        "shown again after a success"
    );

    notes.record(FormatResult::Failed(FormatProblem::AddonMissing(
        LanguageId::Rust,
    )));
    notes.record(FormatResult::Edit("rustfmt"));
    assert_eq!(
        notes.take_pending(),
        Some(SaveNote::Formatted("rustfmt")),
        "a stale problem note is replaced by the formatter that ran"
    );
}

#[test]
fn save_status_mentions_skipped_formatting() {
    assert_eq!(saved_message("main.rs", None), "Saved: main.rs");
    assert_eq!(
        saved_message(
            "main.rs",
            Some(&SaveNote::Skipped("rustfmt not found".to_owned()))
        ),
        "Saved main.rs without formatting: rustfmt not found"
    );
    assert_eq!(
        saved_message("App.tsx", Some(&SaveNote::Formatted("prettier"))),
        "Saved: App.tsx (formatted with prettier)"
    );
    assert_eq!(
        saved_message("main.rs", Some(&SaveNote::AlreadyFormatted("rustfmt"))),
        "Saved: main.rs (already formatted, rustfmt)"
    );
}

#[test]
fn only_a_missing_tool_opens_the_install_modal() {
    let missing = FormatResult::Failed(MISSING_RUSTFMT);
    let show = |offer_dismiss| InstallPrompt::Show {
        tool: "rustfmt",
        offer_dismiss,
    };
    assert_eq!(
        install_prompt(FormatTrigger::Manual, missing, true, &[]),
        show(false)
    );
    assert_eq!(install_prompt(SAVE, missing, true, &[]), show(true));
    // Saves ask even when the document is not the focused one (Save & Close of another tab).
    assert_eq!(install_prompt(SAVE_CLOSE, missing, false, &[]), show(true));
    assert_eq!(
        install_prompt(FormatTrigger::Manual, missing, false, &[]),
        InstallPrompt::None
    );
    for kind in [ToolProblem::Timeout, ToolProblem::Failed, ToolProblem::Io] {
        let failed = FormatResult::Failed(FormatProblem::Tool {
            tool: "rustfmt",
            kind,
        });
        assert_eq!(
            install_prompt(FormatTrigger::Manual, failed, true, &[]),
            InstallPrompt::None
        );
        assert_eq!(install_prompt(SAVE, failed, true, &[]), InstallPrompt::None);
    }
    for result in [
        FormatResult::Edit("rustfmt"),
        FormatResult::AlreadyFormatted("rustfmt"),
        FormatResult::BufferChanged,
        FormatResult::Failed(FormatProblem::AddonMissing(LanguageId::Rust)),
        FormatResult::Failed(FormatProblem::Unsupported("SQL")),
    ] {
        assert_eq!(install_prompt(SAVE, result, true, &[]), InstallPrompt::None);
    }
}

#[test]
fn dont_show_again_silences_only_format_on_save_for_that_tool() {
    let missing = FormatResult::Failed(MISSING_RUSTFMT);
    let dismissed = ["biome".to_owned(), "rustfmt".to_owned()];
    assert_eq!(
        install_prompt(SAVE, missing, true, &dismissed),
        InstallPrompt::Quiet
    );
    assert_eq!(
        install_prompt(FormatTrigger::Manual, missing, true, &dismissed),
        InstallPrompt::Show {
            tool: "rustfmt",
            offer_dismiss: false
        }
    );
    let other = ["biome".to_owned()];
    assert!(matches!(
        install_prompt(SAVE, missing, true, &other),
        InstallPrompt::Show { .. }
    ));
}

#[test]
fn an_undecided_project_formatter_asks_and_saves_without_formatting() {
    let error = FormatError::LocalToolNotAllowed {
        tool: "prettier",
        kind: ProjectCode::Binary,
        path: "/clone/node_modules/.bin/prettier".into(),
        scope: "/clone".into(),
    };
    let problem = FormatProblem::from_error(&error, "biome");
    assert_eq!(
        problem,
        FormatProblem::Tool {
            tool: "prettier",
            kind: ToolProblem::NotAllowed,
        }
    );
    let result = FormatResult::Failed(problem);
    // Not a missing tool: no install modal.
    assert_eq!(install_prompt(SAVE, result, true, &[]), InstallPrompt::None);
    assert!(asks_about_local_tool(FormatTrigger::Manual, true, false));
    assert!(!asks_about_local_tool(FormatTrigger::Manual, false, true));

    let outcome = plan_outcome(SAVE, result, true);
    assert!(!outcome.apply_edit);
    assert_eq!(outcome.save, Some(false));
    // The first save asks and notes it; later saves of the document do neither.
    let mut notes = SaveFormatNotes::default();
    assert!(notes.is_new(result));
    assert!(asks_about_local_tool(SAVE, false, notes.is_new(result)));
    notes.record(result);
    assert_eq!(
        saved_message("app.css", notes.take_pending().as_ref()),
        "Saved app.css without formatting: allow or deny this project's prettier first"
    );
    assert!(!asks_about_local_tool(SAVE, true, notes.is_new(result)));
    notes.record(result);
    assert_eq!(notes.take_pending(), None);
    assert!(!notes.is_new(FormatResult::Edit("prettier")));
}
