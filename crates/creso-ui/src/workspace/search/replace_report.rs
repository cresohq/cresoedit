//! Result text for Project Search → Replace All.

use std::path::PathBuf;

use creso_projects::ReplaceFailure;

/// Files Replace All could not change, kept for the Search panel until dismissed.
pub(crate) struct ReplaceFailures {
    /// Project root the replace ran in; the list is hidden in another project.
    pub(crate) root: PathBuf,
    /// Failed files, sorted by relative path.
    pub(crate) files: Vec<ReplaceFailure>,
}

impl ReplaceFailures {
    /// Heading for the Search panel list, e.g. "2 files could not be changed".
    pub(crate) fn heading(&self) -> String {
        could_not_change_heading(self.files.len())
    }
}

/// Status-bar message after Replace All, and whether it reports a problem.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ReplaceOutcomeMessage {
    pub(crate) text: String,
    pub(crate) is_error: bool,
}

/// Builds the status-bar message for `replacements` in `files` changed files and `failed` files
/// with matches that could not be written.
pub(crate) fn replace_outcome_message(
    replacements: usize,
    files: usize,
    failed: usize,
) -> ReplaceOutcomeMessage {
    let done = if files == 0 {
        String::from(tr!("workspace.replace_report.no_replacements_made"))
    } else {
        tr!(
            "workspace.replace_report.replaced_matches_across_files",
            replacements,
            files
        )
    };
    if failed == 0 {
        return ReplaceOutcomeMessage {
            text: done,
            is_error: false,
        };
    }
    ReplaceOutcomeMessage {
        text: tr!(
            "workspace.replace_report.see_project_search",
            done,
            failed = could_not_change_heading(failed)
        ),
        is_error: true,
    }
}

/// "1 file could not be changed" / "N files could not be changed".
fn could_not_change_heading(failed: usize) -> String {
    tr_n!(
        "workspace.replace_report.files_could_not_be_changed",
        failed
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn message_without_failures_is_unchanged() {
        assert_eq!(
            replace_outcome_message(5, 2, 0),
            ReplaceOutcomeMessage {
                text: String::from("Replaced 5 matches across 2 files"),
                is_error: false,
            }
        );
        assert_eq!(
            replace_outcome_message(0, 0, 0).text,
            "No replacements made"
        );
    }

    #[test]
    fn message_with_failures_counts_them() {
        assert_eq!(
            replace_outcome_message(5, 2, 1),
            ReplaceOutcomeMessage {
                text: String::from(
                    "Replaced 5 matches across 2 files. 1 file could not be changed (see Project Search)"
                ),
                is_error: true,
            }
        );
        assert_eq!(
            replace_outcome_message(0, 0, 3).text,
            "No replacements made. 3 files could not be changed (see Project Search)"
        );
    }
}
