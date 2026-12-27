//! Pure decisions shared by Format Document and Format on save: when to run the formatter, what
//! to do with its result, and which status message to show.

use std::collections::HashSet;
use std::time::Duration;

use creso_core::LanguageId;
use creso_core::formatter::{FormatError, formatter_tool};
use creso_core::language_addons::AddonSpec;

/// Time limit for Format Document. The user asked for formatting and waits for it.
const MANUAL_FORMAT_TIMEOUT: Duration = Duration::from_secs(15);
/// Time limit for Format on save. A slow formatter must not hold the save back for long.
const SAVE_FORMAT_TIMEOUT: Duration = Duration::from_secs(3);

/// Why the formatter runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FormatTrigger {
    /// Format Document: apply the result and report it.
    Manual,
    /// An explicit save with Format on save on: format, then save (and close the tab if asked).
    Save { close_after: bool },
}

impl FormatTrigger {
    pub(crate) const fn timeout(self) -> Duration {
        match self {
            Self::Manual => MANUAL_FORMAT_TIMEOUT,
            Self::Save { .. } => SAVE_FORMAT_TIMEOUT,
        }
    }

    /// `Some(close_after)` when the document is saved after formatting.
    const fn save_after(self) -> Option<bool> {
        match self {
            Self::Manual => None,
            Self::Save { close_after } => Some(close_after),
        }
    }
}

/// Folds a new request into the format already running for the same document, so a save that
/// arrives while formatting is in flight saves once the result is applied.
pub(crate) const fn merge_trigger(
    running: FormatTrigger,
    requested: FormatTrigger,
) -> FormatTrigger {
    match (running, requested) {
        (FormatTrigger::Manual, other) | (other, FormatTrigger::Manual) => other,
        (FormatTrigger::Save { close_after: a }, FormatTrigger::Save { close_after: b }) => {
            FormatTrigger::Save {
                close_after: a || b,
            }
        }
    }
}

/// What kept a document from being formatted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FormatProblem {
    /// The language has no formatter.
    Unsupported(&'static str),
    /// The language extension is not installed.
    AddonMissing(LanguageId),
    /// Several extension formatters handle the language, and the user has not picked one.
    Choose(&'static str),
    /// The formatter tool could not format the buffer.
    Tool {
        tool: &'static str,
        kind: ToolProblem,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ToolProblem {
    Missing,
    /// The project has its own copy of the tool, and the user has not allowed or denied it yet.
    NotAllowed,
    Timeout,
    Failed,
    Io,
}

impl FormatProblem {
    const fn tool(tool: &'static str, kind: ToolProblem) -> Self {
        Self::Tool { tool, kind }
    }

    pub(crate) const fn from_error(error: &FormatError, tool: &'static str) -> Self {
        let kind = match error {
            FormatError::Unsupported(language) => return Self::Unsupported(language),
            // Errors name the tool that ran; the project can pick Prettier over the default Biome.
            FormatError::MissingTool(ran) => return Self::tool(ran, ToolProblem::Missing),
            FormatError::LocalToolNotAllowed { tool: ran, .. } => {
                return Self::tool(ran, ToolProblem::NotAllowed);
            }
            FormatError::Timeout(ran) => return Self::tool(ran, ToolProblem::Timeout),
            FormatError::Failed { tool: ran, .. } => return Self::tool(ran, ToolProblem::Failed),
            FormatError::Io(_) => ToolProblem::Io,
        };
        Self::tool(tool, kind)
    }

    /// Which note this is for deduplication: one per tool (or reason) and document.
    const fn key(self) -> &'static str {
        match self {
            Self::Unsupported(_) => "unsupported",
            Self::AddonMissing(_) => "addon",
            Self::Choose(_) => "choose",
            Self::Tool { tool, .. } => tool,
        }
    }

    /// Short reason appended to the save status.
    pub(crate) fn save_note(self) -> String {
        match self {
            Self::Unsupported(language) => tr!("workspace.policy.no_formatter_for", language),
            Self::AddonMissing(language) => {
                tr!(
                    "workspace.policy.install_from_extensions_languages",
                    language = language.display_name()
                )
            }
            Self::Choose(language) => {
                tr!(
                    "workspace.policy.pick_a_formatter_in_settings_editor",
                    language
                )
            }
            Self::Tool { tool, kind } => match kind {
                ToolProblem::Missing => tr!("workspace.policy.not_found", tool),
                ToolProblem::NotAllowed => {
                    tr!("workspace.policy.allow_or_deny_this_projects_first", tool)
                }
                ToolProblem::Timeout => tr!("workspace.policy.timed_out", tool),
                ToolProblem::Failed => tr!("workspace.policy.reported_an_error", tool),
                ToolProblem::Io => tr!("workspace.policy.could_not_run", tool),
            },
        }
    }
}

/// Checks before starting a formatter process. Returns the tool to run.
pub(crate) const fn check_formatter(
    language: LanguageId,
    addon_installed: bool,
) -> Result<&'static str, FormatProblem> {
    let Some(tool) = formatter_tool(language) else {
        return Err(FormatProblem::Unsupported(language.display_name()));
    };
    if !addon_installed {
        return Err(FormatProblem::AddonMissing(language));
    }
    Ok(tool)
}

/// What the formatter produced for the document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FormatResult {
    /// The named formatter changed the text.
    Edit(&'static str),
    /// The named formatter left the text as it was.
    AlreadyFormatted(&'static str),
    /// The buffer, its language, or its path changed while the formatter ran.
    BufferChanged,
    /// No result: see the problem.
    Failed(FormatProblem),
}

/// Status message after formatting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum FormatMessage {
    None,
    Info(String),
    /// The language extension is missing: [`language_missing_message`] with a link to it.
    LanguageMissing(LanguageId),
    /// Report the formatter error itself (Format Document only).
    Error,
}

/// What to do once the formatter finished (or could not start).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FormatOutcome {
    pub(crate) apply_edit: bool,
    pub(crate) message: FormatMessage,
    /// `Some(close_after)` when the document is saved now.
    pub(crate) save: Option<bool>,
}

/// Decides how a formatter result is applied. `active` is whether the document is the focused
/// one; Format Document only reports on the document the user is looking at.
pub(crate) fn plan_outcome(
    trigger: FormatTrigger,
    result: FormatResult,
    active: bool,
) -> FormatOutcome {
    let apply_edit = matches!(result, FormatResult::Edit(_));
    if let Some(close_after) = trigger.save_after() {
        return FormatOutcome {
            apply_edit,
            message: FormatMessage::None,
            save: Some(close_after),
        };
    }
    let message = if active {
        match result {
            FormatResult::Edit(tool) => {
                FormatMessage::Info(tr!("workspace.policy.formatted_with", tool))
            }
            FormatResult::AlreadyFormatted(tool) => {
                FormatMessage::Info(tr!("workspace.policy.document_is_already_formatted", tool))
            }
            FormatResult::BufferChanged => FormatMessage::Info(
                tr!("workspace.policy.formatting_skipped_because_the").to_owned(),
            ),
            FormatResult::Failed(FormatProblem::AddonMissing(language)) => {
                FormatMessage::LanguageMissing(language)
            }
            FormatResult::Failed(FormatProblem::Choose(language)) => FormatMessage::Info(tr!(
                "workspace.policy.several_extensions_format_pick_one_in",
                language
            )),
            FormatResult::Failed(_) => FormatMessage::Error,
        }
    } else {
        FormatMessage::None
    };
    FormatOutcome {
        apply_edit,
        message,
        save: None,
    }
}

/// Format Document's hint when `language` has no extension installed.
pub(crate) fn language_missing_message(language: LanguageId) -> String {
    tr!(
        "workspace.policy.install_from_extensions_languages_to",
        language = language.display_name()
    )
}

/// Extensions search text that lists the language extension for `language`.
pub(crate) fn language_extension_filter(language: LanguageId) -> String {
    AddonSpec::for_language(language).map_or_else(
        || "type:language".to_owned(),
        |spec| format!("type:language id:{}", spec.id),
    )
}

/// What a failed format does about a formatter that is not installed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InstallPrompt {
    /// No missing tool, or nothing to show for it.
    None,
    /// Open the install modal for `tool`. `offer_dismiss` adds "Don't show again" (Format on
    /// save only: Format Document run by hand always asks).
    Show {
        tool: &'static str,
        offer_dismiss: bool,
    },
    /// Format on save for a tool the user turned the prompt off for: save without formatting and
    /// without a note.
    Quiet,
}

/// Decides whether a format result opens the install modal. `dismissed` lists the tools whose
/// prompt was turned off for Format on save; `active` is whether the document is the focused one
/// (Format Document only reports on the document the user is looking at).
pub(crate) fn install_prompt(
    trigger: FormatTrigger,
    result: FormatResult,
    active: bool,
    dismissed: &[String],
) -> InstallPrompt {
    let FormatResult::Failed(FormatProblem::Tool {
        tool,
        kind: ToolProblem::Missing,
    }) = result
    else {
        return InstallPrompt::None;
    };
    match trigger {
        FormatTrigger::Manual if active => InstallPrompt::Show {
            tool,
            offer_dismiss: false,
        },
        FormatTrigger::Manual => InstallPrompt::None,
        FormatTrigger::Save { .. } if dismissed.iter().any(|name| name == tool) => {
            InstallPrompt::Quiet
        }
        FormatTrigger::Save { .. } => InstallPrompt::Show {
            tool,
            offer_dismiss: true,
        },
    }
}

/// Whether a format that stopped at a project's own formatter asks the user to allow it.
///
/// Format Document asks on the document the user is looking at. Format on save (the save goes
/// through unformatted) asks only when the save note is `new_note` ([`SaveFormatNotes::is_new`]),
/// so cancelling the question does not bring it back on every save of the same document.
pub(crate) const fn asks_about_local_tool(
    trigger: FormatTrigger,
    active: bool,
    new_note: bool,
) -> bool {
    match trigger {
        FormatTrigger::Manual => active,
        FormatTrigger::Save { .. } => new_note,
    }
}

/// Format-on-save notes for one document: each problem is shown once per tool (or reason) until
/// formatting the document succeeds again.
#[derive(Debug, Default)]
pub(crate) struct SaveFormatNotes {
    shown: HashSet<&'static str>,
    pending: Option<SaveNote>,
}

/// What the save status says about Format on save.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SaveNote {
    /// The named formatter changed the text before the save.
    Formatted(&'static str),
    /// The named formatter found nothing to change.
    AlreadyFormatted(&'static str),
    /// Saved without formatting, for this reason.
    Skipped(String),
}

impl SaveFormatNotes {
    /// Records the result of a format-on-save run for the following save status: which formatter
    /// ran, or a problem the first time it happens. Any older note is dropped.
    pub(crate) fn record(&mut self, result: FormatResult) {
        self.pending = None;
        match result {
            FormatResult::Edit(tool) => {
                self.shown.clear();
                self.pending = Some(SaveNote::Formatted(tool));
            }
            FormatResult::AlreadyFormatted(tool) => {
                self.shown.clear();
                self.pending = Some(SaveNote::AlreadyFormatted(tool));
            }
            FormatResult::BufferChanged => {}
            FormatResult::Failed(problem) => {
                if self.shown.insert(problem.key()) {
                    self.pending = Some(SaveNote::Skipped(problem.save_note()));
                }
            }
        }
    }

    /// Whether [`Self::record`] would note `result` as a problem not shown yet.
    pub(crate) fn is_new(&self, result: FormatResult) -> bool {
        match result {
            FormatResult::Failed(problem) => !self.shown.contains(problem.key()),
            _ => false,
        }
    }

    /// Takes the note for the save that is completing now.
    pub(crate) const fn take_pending(&mut self) -> Option<SaveNote> {
        self.pending.take()
    }
}

/// Status text once a document was written.
pub(crate) fn saved_message(display_name: &str, note: Option<&SaveNote>) -> String {
    match note {
        None => tr!("workspace.policy.saved", display_name),
        Some(SaveNote::Formatted(tool)) => {
            tr!("workspace.policy.saved_formatted_with", display_name, tool)
        }
        Some(SaveNote::AlreadyFormatted(tool)) => {
            tr!(
                "workspace.policy.saved_already_formatted",
                display_name,
                tool
            )
        }
        Some(SaveNote::Skipped(reason)) => {
            tr!(
                "workspace.policy.saved_without_formatting",
                display_name,
                reason
            )
        }
    }
}

#[cfg(test)]
mod tests;
