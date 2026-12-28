//! Pull request model and parsing of `gh pr … --json` output.

mod commands;
#[cfg(test)]
mod tests;

pub use commands::{OPEN_PR_LIST_LIMIT, open_pr_list_is_truncated};

use serde::{Deserialize, Serialize};

/// Fields requested for the PR list.
pub(crate) const LIST_FIELDS: &str = "number,title,author,headRefName,baseRefName,isDraft,reviewDecision,statusCheckRollup,url,updatedAt,state,isCrossRepository";
/// Fields requested for one PR's detail.
pub(crate) const DETAIL_FIELDS: &str = "number,title,author,headRefName,baseRefName,isDraft,reviewDecision,statusCheckRollup,url,updatedAt,state,isCrossRepository,body,reviews,comments,files,mergeable";

/// Combined CI check result of a pull request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CheckState {
    /// No checks reported.
    None,
    /// At least one check is still running and none failed.
    Pending,
    /// All checks passed (or were skipped/neutral).
    Passing,
    /// At least one check failed.
    Failing,
}

impl CheckState {
    /// Short label for list rows.
    pub const fn label(self) -> &'static str {
        match self {
            Self::None => "No checks",
            Self::Pending => "Checks running",
            Self::Passing => "Checks passed",
            Self::Failing => "Checks failed",
        }
    }
}

/// Review decision of a pull request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReviewState {
    /// No decision required or none reported.
    None,
    /// Waiting for a required review.
    ReviewRequired,
    /// Approved.
    Approved,
    /// Changes requested.
    ChangesRequested,
}

impl ReviewState {
    /// Maps GitHub's `reviewDecision` value.
    pub fn from_decision(decision: &str) -> Self {
        match decision {
            "APPROVED" => Self::Approved,
            "CHANGES_REQUESTED" => Self::ChangesRequested,
            "REVIEW_REQUIRED" => Self::ReviewRequired,
            _ => Self::None,
        }
    }

    /// Short label for list rows (`None` has no label).
    pub const fn label(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::ReviewRequired => Some("Review required"),
            Self::Approved => Some("Approved"),
            Self::ChangesRequested => Some("Changes requested"),
        }
    }
}

/// Lifecycle state of a pull request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PullRequestState {
    /// Open.
    Open,
    /// Closed without merging.
    Closed,
    /// Merged.
    Merged,
}

impl PullRequestState {
    fn from_gh(state: &str) -> Self {
        match state {
            "MERGED" => Self::Merged,
            "CLOSED" => Self::Closed,
            _ => Self::Open,
        }
    }
}

/// One row of the PR list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullRequestSummary {
    /// PR number.
    pub number: u64,
    /// Title.
    pub title: String,
    /// Author login.
    pub author: String,
    /// Source branch.
    pub head: String,
    /// Target branch.
    pub base: String,
    /// Draft flag.
    pub is_draft: bool,
    /// Combined check result.
    pub checks: CheckState,
    /// Review decision.
    pub review: ReviewState,
    /// Web URL.
    pub url: String,
    /// Last update (ISO 8601).
    pub updated_at: String,
    /// Open / closed / merged.
    pub state: PullRequestState,
    /// The head branch lives in a fork.
    pub is_cross_repository: bool,
}

/// One CI check of a PR.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckSummary {
    /// Check or status context name.
    pub name: String,
    /// Result of this check.
    pub state: CheckState,
    /// Link to the run, when reported.
    pub url: Option<String>,
}

/// A submitted review.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewSummary {
    /// Reviewer login.
    pub author: String,
    /// `APPROVED`, `CHANGES_REQUESTED`, `COMMENTED`, …
    pub state: String,
    /// Review body (Markdown).
    pub body: String,
    /// Submission time (ISO 8601).
    pub submitted_at: String,
}

/// A conversation comment or inline review comment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrComment {
    /// Author login.
    pub author: String,
    /// Comment body (Markdown).
    pub body: String,
    /// Creation time (ISO 8601).
    pub created_at: String,
    /// File and line for inline review comments.
    pub location: Option<(String, Option<u64>)>,
}

/// A changed file of a PR.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrFile {
    /// Repository-relative path.
    pub path: String,
    /// Added lines.
    pub additions: u64,
    /// Deleted lines.
    pub deletions: u64,
}

/// Everything the PR detail view shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullRequestDetail {
    /// List-level fields.
    pub summary: PullRequestSummary,
    /// Description (Markdown).
    pub body: String,
    /// Individual checks.
    pub checks: Vec<CheckSummary>,
    /// Submitted reviews with a body or a decision.
    pub reviews: Vec<ReviewSummary>,
    /// Conversation comments followed by inline review comments.
    pub comments: Vec<PrComment>,
    /// Why the inline review comments are missing from `comments`.
    pub inline_comments_error: Option<String>,
    /// Changed files.
    pub files: Vec<PrFile>,
    /// `MERGEABLE`, `CONFLICTING`, or `UNKNOWN`.
    pub mergeable: String,
}

/// How a PR is merged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MergeMethod {
    /// Squash into one commit.
    #[default]
    Squash,
    /// Merge commit.
    Merge,
    /// Rebase onto the base branch.
    Rebase,
}

impl MergeMethod {
    /// All methods in menu order.
    pub const ALL: [Self; 3] = [Self::Squash, Self::Merge, Self::Rebase];

    /// `gh pr merge` flag.
    pub const fn flag(self) -> &'static str {
        match self {
            Self::Squash => "--squash",
            Self::Merge => "--merge",
            Self::Rebase => "--rebase",
        }
    }

    /// Button label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Squash => "Squash and merge",
            Self::Merge => "Create a merge commit",
            Self::Rebase => "Rebase and merge",
        }
    }
}

/// A review verdict submitted with `gh pr review`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewAction {
    /// Plain review comment.
    Comment,
    /// Approve.
    Approve,
    /// Request changes (needs a message).
    RequestChanges,
}

impl ReviewAction {
    /// `gh pr review` flag.
    pub const fn flag(self) -> &'static str {
        match self {
            Self::Comment => "--comment",
            Self::Approve => "--approve",
            Self::RequestChanges => "--request-changes",
        }
    }
}

#[derive(Debug, Default, Deserialize)]
struct RawAuthor {
    #[serde(default)]
    login: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawCheck {
    #[serde(default, rename = "__typename")]
    typename: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    context: Option<String>,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    conclusion: Option<String>,
    #[serde(default)]
    state: Option<String>,
    #[serde(default)]
    details_url: Option<String>,
    #[serde(default)]
    target_url: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPr {
    number: u64,
    #[serde(default)]
    title: String,
    #[serde(default)]
    author: Option<RawAuthor>,
    #[serde(default)]
    head_ref_name: String,
    #[serde(default)]
    base_ref_name: String,
    #[serde(default)]
    is_draft: bool,
    #[serde(default)]
    review_decision: Option<String>,
    #[serde(default)]
    status_check_rollup: Option<Vec<RawCheck>>,
    #[serde(default)]
    url: String,
    #[serde(default)]
    updated_at: String,
    #[serde(default)]
    state: String,
    #[serde(default)]
    is_cross_repository: bool,
    #[serde(default)]
    body: String,
    #[serde(default)]
    reviews: Vec<RawReview>,
    #[serde(default)]
    comments: Vec<RawComment>,
    #[serde(default)]
    files: Vec<RawFile>,
    #[serde(default)]
    mergeable: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawReview {
    #[serde(default)]
    author: Option<RawAuthor>,
    #[serde(default)]
    state: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    submitted_at: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawComment {
    #[serde(default)]
    author: Option<RawAuthor>,
    #[serde(default)]
    body: String,
    #[serde(default)]
    created_at: String,
}

#[derive(Debug, Default, Deserialize)]
struct RawFile {
    #[serde(default)]
    path: String,
    #[serde(default)]
    additions: u64,
    #[serde(default)]
    deletions: u64,
}

/// Inline review comment from `gh api repos/{owner}/{repo}/pulls/N/comments`.
#[derive(Debug, Default, Deserialize)]
struct RawInlineComment {
    #[serde(default)]
    user: Option<RawAuthor>,
    #[serde(default)]
    body: String,
    #[serde(default)]
    path: String,
    #[serde(default)]
    line: Option<u64>,
    #[serde(default)]
    original_line: Option<u64>,
    #[serde(default)]
    created_at: String,
}

fn author_login(author: Option<RawAuthor>) -> String {
    author
        .map(|a| a.login)
        .filter(|login| !login.is_empty())
        .unwrap_or_else(|| String::from("ghost"))
}

/// Maps a single check entry (`CheckRun` or `StatusContext`).
fn check_state(check: &RawCheck) -> CheckState {
    if check.typename == "StatusContext" || check.state.is_some() && check.status.is_none() {
        return match check.state.as_deref().unwrap_or_default() {
            "SUCCESS" => CheckState::Passing,
            "FAILURE" | "ERROR" => CheckState::Failing,
            _ => CheckState::Pending,
        };
    }
    if check.status.as_deref() != Some("COMPLETED") {
        return CheckState::Pending;
    }
    match check.conclusion.as_deref().unwrap_or_default() {
        "SUCCESS" | "NEUTRAL" | "SKIPPED" => CheckState::Passing,
        _ => CheckState::Failing,
    }
}

/// Combines individual check states: any failure wins, then pending, then passing.
pub fn rollup_checks(states: impl IntoIterator<Item = CheckState>) -> CheckState {
    states
        .into_iter()
        .fold(CheckState::None, |acc, state| match (acc, state) {
            (CheckState::Failing, _) | (_, CheckState::Failing) => CheckState::Failing,
            (CheckState::Pending, _) | (_, CheckState::Pending) => CheckState::Pending,
            (CheckState::Passing, _) | (_, CheckState::Passing) => CheckState::Passing,
            (CheckState::None, CheckState::None) => CheckState::None,
        })
}

fn summary_from_raw(raw: &mut RawPr) -> PullRequestSummary {
    let checks = rollup_checks(
        raw.status_check_rollup
            .as_deref()
            .unwrap_or_default()
            .iter()
            .map(check_state),
    );
    PullRequestSummary {
        number: raw.number,
        title: std::mem::take(&mut raw.title),
        author: author_login(raw.author.take()),
        head: std::mem::take(&mut raw.head_ref_name),
        base: std::mem::take(&mut raw.base_ref_name),
        is_draft: raw.is_draft,
        checks,
        review: ReviewState::from_decision(raw.review_decision.as_deref().unwrap_or_default()),
        url: std::mem::take(&mut raw.url),
        updated_at: std::mem::take(&mut raw.updated_at),
        state: PullRequestState::from_gh(&raw.state),
        is_cross_repository: raw.is_cross_repository,
    }
}

/// Parses `gh pr list --json …` output.
///
/// # Errors
///
/// Returns a JSON error when the output is not a PR array.
pub fn parse_pr_list(json: &str) -> Result<Vec<PullRequestSummary>, serde_json::Error> {
    let raw: Vec<RawPr> = serde_json::from_str(json)?;
    Ok(raw
        .into_iter()
        .map(|mut pr| summary_from_raw(&mut pr))
        .collect())
}

/// Parses `gh pr view --json …` output plus the inline comments from `gh api`.
///
/// # Errors
///
/// Returns a JSON error when either output has an unexpected shape.
pub fn parse_pr_detail(
    json: &str,
    inline_comments_json: Option<&str>,
) -> Result<PullRequestDetail, serde_json::Error> {
    let mut raw: RawPr = serde_json::from_str(json)?;
    let summary = summary_from_raw(&mut raw);
    let checks = raw
        .status_check_rollup
        .take()
        .unwrap_or_default()
        .into_iter()
        .map(|check| CheckSummary {
            state: check_state(&check),
            name: check
                .name
                .or(check.context)
                .unwrap_or_else(|| String::from("check")),
            url: check.details_url.or(check.target_url),
        })
        .collect();
    let reviews = raw
        .reviews
        .into_iter()
        .filter(|review| !review.body.trim().is_empty() || review.state != "COMMENTED")
        .map(|review| ReviewSummary {
            author: author_login(review.author),
            state: review.state,
            body: review.body,
            submitted_at: review.submitted_at.unwrap_or_default(),
        })
        .collect();
    let mut comments: Vec<PrComment> = raw
        .comments
        .into_iter()
        .map(|comment| PrComment {
            author: author_login(comment.author),
            body: comment.body,
            created_at: comment.created_at,
            location: None,
        })
        .collect();
    if let Some(inline) = inline_comments_json {
        let inline: Vec<RawInlineComment> = serde_json::from_str(inline)?;
        comments.extend(inline.into_iter().map(|comment| PrComment {
            author: author_login(comment.user),
            body: comment.body,
            created_at: comment.created_at,
            location: Some((comment.path, comment.line.or(comment.original_line))),
        }));
    }
    let files = raw
        .files
        .into_iter()
        .map(|file| PrFile {
            path: file.path,
            additions: file.additions,
            deletions: file.deletions,
        })
        .collect();
    Ok(PullRequestDetail {
        summary,
        body: raw.body,
        checks,
        reviews,
        comments,
        inline_comments_error: None,
        files,
        mergeable: raw.mergeable,
    })
}
