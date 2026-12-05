//! Issue queries and edits used by Creso Pilot, plus repository info.

use serde::Deserialize;

use crate::{GhCli, GhError};

const ISSUE_FIELDS: &str = "number,title,body,labels,createdAt,url,state";

/// Open or closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IssueState {
    /// Open.
    Open,
    /// Closed (completed or not planned).
    Closed,
}

/// An issue as Creso Pilot needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssueSummary {
    /// Issue number.
    pub number: u64,
    /// Title.
    pub title: String,
    /// Body (Markdown).
    pub body: String,
    /// Label names.
    pub labels: Vec<String>,
    /// Creation time (ISO 8601, sorts chronologically).
    pub created_at: String,
    /// Web URL.
    pub url: String,
    /// Open or closed.
    pub state: IssueState,
}

impl IssueSummary {
    /// Returns `true` when the issue carries `label` (case-insensitive).
    pub fn has_label(&self, label: &str) -> bool {
        self.labels
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(label))
    }
}

/// Repository name and default branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoInfo {
    /// `owner/name`.
    pub name_with_owner: String,
    /// Default branch (e.g. `main`).
    pub default_branch: String,
}

#[derive(Debug, Deserialize)]
struct RawLabel {
    #[serde(default)]
    name: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawIssue {
    number: u64,
    #[serde(default)]
    title: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    labels: Vec<RawLabel>,
    #[serde(default)]
    created_at: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    state: String,
}

impl From<RawIssue> for IssueSummary {
    fn from(raw: RawIssue) -> Self {
        Self {
            number: raw.number,
            title: raw.title,
            body: raw.body,
            labels: raw.labels.into_iter().map(|label| label.name).collect(),
            created_at: raw.created_at,
            url: raw.url,
            state: if raw.state.eq_ignore_ascii_case("closed") {
                IssueState::Closed
            } else {
                IssueState::Open
            },
        }
    }
}

/// Parses `gh issue list --json …` output.
///
/// # Errors
///
/// Returns a JSON error when the output is not an issue array.
pub fn parse_issue_list(json: &str) -> Result<Vec<IssueSummary>, serde_json::Error> {
    let raw: Vec<RawIssue> = serde_json::from_str(json)?;
    Ok(raw.into_iter().map(IssueSummary::from).collect())
}

/// Parses `gh issue view --json …` output.
///
/// # Errors
///
/// Returns a JSON error for an unexpected shape.
pub fn parse_issue(json: &str) -> Result<IssueSummary, serde_json::Error> {
    serde_json::from_str::<RawIssue>(json).map(IssueSummary::from)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawRepo {
    #[serde(default)]
    name_with_owner: String,
    #[serde(default)]
    default_branch_ref: Option<RawLabel>,
}

/// Parses `gh repo view --json nameWithOwner,defaultBranchRef`.
///
/// # Errors
///
/// Returns a JSON error for an unexpected shape.
pub fn parse_repo_info(json: &str) -> Result<RepoInfo, serde_json::Error> {
    let raw: RawRepo = serde_json::from_str(json)?;
    Ok(RepoInfo {
        name_with_owner: raw.name_with_owner,
        default_branch: raw
            .default_branch_ref
            .map(|branch| branch.name)
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| String::from("main")),
    })
}

/// Parses `gh issue list --json number` output into the set of numbers.
fn parse_numbers(json: &str) -> Result<Vec<u64>, serde_json::Error> {
    #[derive(Deserialize)]
    struct Num {
        number: u64,
    }
    let raw: Vec<Num> = serde_json::from_str(json)?;
    Ok(raw.into_iter().map(|n| n.number).collect())
}

impl GhCli {
    /// Lists open issues carrying `label`.
    ///
    /// # Errors
    ///
    /// Returns [`GhError`] when `gh` fails or prints unexpected JSON.
    pub fn open_issues_with_label(&self, label: &str) -> Result<Vec<IssueSummary>, GhError> {
        let out = self.run(&[
            "issue",
            "list",
            "--state",
            "open",
            "--label",
            label,
            "--limit",
            "200",
            "--json",
            ISSUE_FIELDS,
        ])?;
        Ok(parse_issue_list(&out)?)
    }

    /// The subset of `numbers` that are still open (`Depends on #N` checks). An issue that
    /// cannot be loaded counts as open, so the Pilot waits rather than starting too early.
    pub fn open_among(&self, numbers: &[u64]) -> Vec<u64> {
        numbers
            .iter()
            .copied()
            .filter(|number| {
                self.issue(*number)
                    .map_or(true, |issue| issue.state == IssueState::Open)
            })
            .collect()
    }

    /// Numbers of all open issues (used to check `Depends on #N`).
    ///
    /// # Errors
    ///
    /// Returns [`GhError`] when `gh` fails or prints unexpected JSON.
    pub fn open_issue_numbers(&self) -> Result<Vec<u64>, GhError> {
        let out = self.run(&[
            "issue", "list", "--state", "open", "--limit", "1000", "--json", "number",
        ])?;
        Ok(parse_numbers(&out)?)
    }

    /// Loads one issue.
    ///
    /// # Errors
    ///
    /// Returns [`GhError`] when `gh` fails or prints unexpected JSON.
    pub fn issue(&self, number: u64) -> Result<IssueSummary, GhError> {
        let out = self.run(&["issue", "view", &number.to_string(), "--json", ISSUE_FIELDS])?;
        Ok(parse_issue(&out)?)
    }

    /// Adds and removes labels. Missing labels are created first so `--add-label` cannot fail.
    ///
    /// # Errors
    ///
    /// Returns [`GhError`] when `gh` fails.
    pub fn edit_issue_labels(
        &self,
        number: u64,
        add: &[&str],
        remove: &[&str],
    ) -> Result<(), GhError> {
        for label in add {
            // `--force` is not used: an existing label keeps its color and description.
            let _ = self.run(&["label", "create", label]);
        }
        let number_arg = number.to_string();
        let mut args = vec!["issue", "edit", number_arg.as_str()];
        for label in add {
            args.extend(["--add-label", label]);
        }
        for label in remove {
            args.extend(["--remove-label", label]);
        }
        if args.len() > 3 {
            self.run(&args)?;
        }
        Ok(())
    }

    /// Posts an issue comment.
    ///
    /// # Errors
    ///
    /// Returns [`GhError`] when `gh` fails.
    pub fn issue_comment(&self, number: u64, body: &str) -> Result<(), GhError> {
        self.run_with_stdin(
            &["issue", "comment", &number.to_string(), "--body-file", "-"],
            body,
        )?;
        Ok(())
    }

    /// Closes an issue as completed.
    ///
    /// # Errors
    ///
    /// Returns [`GhError`] when `gh` fails.
    pub fn close_issue(&self, number: u64) -> Result<(), GhError> {
        self.run(&[
            "issue",
            "close",
            &number.to_string(),
            "--reason",
            "completed",
        ])?;
        Ok(())
    }

    /// Repository name and default branch.
    ///
    /// # Errors
    ///
    /// Returns [`GhError`] when `gh` fails or prints unexpected JSON.
    pub fn repo_info(&self) -> Result<RepoInfo, GhError> {
        let out = self.run(&["repo", "view", "--json", "nameWithOwner,defaultBranchRef"])?;
        Ok(parse_repo_info(&out)?)
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use super::{IssueState, parse_issue, parse_issue_list, parse_numbers, parse_repo_info};

    #[test]
    fn parses_issue_list_with_labels() -> Result<(), Box<dyn Error>> {
        let json = r#"[{"number":4,"title":"T","body":"Depends on #2","createdAt":"2026-01-02",
            "labels":[{"name":"agent:ready"},{"name":"Priority"}],"url":"u","state":"OPEN"}]"#;
        let issues = parse_issue_list(json)?;
        let issue = issues.first().ok_or("missing issue")?;
        assert_eq!(issue.number, 4);
        assert!(issue.has_label("priority"));
        assert!(!issue.has_label("bug"));
        assert_eq!(issue.state, IssueState::Open);
        Ok(())
    }

    #[test]
    fn parses_closed_issue_and_numbers() -> Result<(), Box<dyn Error>> {
        assert_eq!(
            parse_issue(r#"{"number":2,"state":"CLOSED"}"#)?.state,
            IssueState::Closed
        );
        assert_eq!(parse_numbers(r#"[{"number":1},{"number":7}]"#)?, [1, 7]);
        Ok(())
    }

    #[test]
    fn repo_info_falls_back_to_main() -> Result<(), Box<dyn Error>> {
        let info =
            parse_repo_info(r#"{"nameWithOwner":"o/r","defaultBranchRef":{"name":"trunk"}}"#)?;
        assert_eq!(info.default_branch, "trunk");
        let empty = parse_repo_info(r#"{"nameWithOwner":"o/r","defaultBranchRef":null}"#)?;
        assert_eq!(empty.default_branch, "main");
        Ok(())
    }
}
