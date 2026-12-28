//! `gh pr` commands. All of them block: call them on a background thread.

use super::{
    DETAIL_FIELDS, LIST_FIELDS, MergeMethod, PullRequestDetail, PullRequestSummary, ReviewAction,
    parse_pr_detail, parse_pr_list,
};
use crate::{GhCli, GhError};

/// Upper bound for [`GhCli::list_open_prs`]. A list with this many entries may be truncated.
pub const OPEN_PR_LIST_LIMIT: usize = 100;

/// Returns `true` when `prs` reached [`OPEN_PR_LIST_LIMIT`] and may be missing older open PRs.
pub const fn open_pr_list_is_truncated(prs: &[PullRequestSummary]) -> bool {
    prs.len() >= OPEN_PR_LIST_LIMIT
}

impl GhCli {
    /// Lists the repository's open pull requests.
    ///
    /// # Errors
    ///
    /// Returns [`GhError`] when `gh` fails or prints unexpected JSON.
    pub fn list_open_prs(&self) -> Result<Vec<PullRequestSummary>, GhError> {
        let limit = OPEN_PR_LIST_LIMIT.to_string();
        let out = self.run(&[
            "pr",
            "list",
            "--state",
            "open",
            "--limit",
            &limit,
            "--json",
            LIST_FIELDS,
        ])?;
        Ok(parse_pr_list(&out)?)
    }

    /// Lists PRs (any state) whose head is `branch`, newest first.
    ///
    /// # Errors
    ///
    /// Returns [`GhError`] when `gh` fails or prints unexpected JSON.
    pub fn prs_for_branch(&self, branch: &str) -> Result<Vec<PullRequestSummary>, GhError> {
        let out = self.run(&[
            "pr",
            "list",
            "--state",
            "all",
            "--head",
            branch,
            "--limit",
            "5",
            "--json",
            LIST_FIELDS,
        ])?;
        Ok(parse_pr_list(&out)?)
    }

    /// Loads one PR with checks, reviews, comments (including inline review comments), and files.
    ///
    /// # Errors
    ///
    /// Returns [`GhError`] when `gh` fails or prints unexpected JSON.
    pub fn pr_detail(&self, number: u64) -> Result<PullRequestDetail, GhError> {
        let number_arg = number.to_string();
        let out = self.run(&["pr", "view", &number_arg, "--json", DETAIL_FIELDS])?;
        let endpoint = format!("repos/{{owner}}/{{repo}}/pulls/{number}/comments?per_page=100");
        // A failing `gh api` keeps the rest of the detail.
        let inline = self.run(&["api", &endpoint]);
        let mut detail = parse_pr_detail(&out, inline.as_deref().ok())?;
        detail.inline_comments_error = inline.err().map(|err| err.to_string());
        Ok(detail)
    }

    /// Current state of a PR (open / closed / merged).
    ///
    /// # Errors
    ///
    /// Returns [`GhError`] when `gh` fails or prints unexpected JSON.
    pub fn pr_state(&self, number: u64) -> Result<super::PullRequestState, GhError> {
        let out = self.run(&["pr", "view", &number.to_string(), "--json", "number,state"])?;
        Ok(parse_pr_detail(&out, None)?.summary.state)
    }

    /// Returns the PR's unified diff.
    ///
    /// # Errors
    ///
    /// Returns [`GhError`] when `gh` fails.
    pub fn pr_diff(&self, number: u64) -> Result<String, GhError> {
        self.run(&["pr", "diff", &number.to_string(), "--color", "never"])
    }

    /// Posts a conversation comment.
    ///
    /// # Errors
    ///
    /// Returns [`GhError`] for an empty body or when `gh` fails.
    pub fn pr_comment(&self, number: u64, body: &str) -> Result<(), GhError> {
        require_text(body, "Write a comment first.")?;
        self.run_with_stdin(
            &["pr", "comment", &number.to_string(), "--body-file", "-"],
            body,
        )?;
        Ok(())
    }

    /// Submits a review. Request changes and comment reviews need a body.
    ///
    /// # Errors
    ///
    /// Returns [`GhError`] for a missing body or when `gh` fails.
    pub fn pr_review(&self, number: u64, action: ReviewAction, body: &str) -> Result<(), GhError> {
        if action != ReviewAction::Approve {
            require_text(body, "Write a review message first.")?;
        }
        let number_arg = number.to_string();
        let mut args = vec!["pr", "review", number_arg.as_str(), action.flag()];
        if body.trim().is_empty() {
            self.run(&args)?;
        } else {
            args.extend(["--body-file", "-"]);
            self.run_with_stdin(&args, body)?;
        }
        Ok(())
    }

    /// Merges a PR. With `delete_branch`, the head branch is deleted afterwards when it lives in
    /// this repository (never for forks); the local checkout is never touched (unlike
    /// `gh pr merge --delete-branch`).
    ///
    /// # Errors
    ///
    /// Returns [`GhError`] when the merge fails. A failed branch deletion after a successful
    /// merge is ignored.
    pub fn pr_merge(
        &self,
        number: u64,
        method: MergeMethod,
        delete_branch: bool,
        pr: &PullRequestSummary,
    ) -> Result<(), GhError> {
        let head_branch = pr.head.as_str();
        self.run(&["pr", "merge", &number.to_string(), method.flag()])?;
        if delete_branch && !pr.is_cross_repository && !head_branch.trim().is_empty() {
            let endpoint = format!(
                "repos/{{owner}}/{{repo}}/git/refs/heads/{}",
                encode_ref(head_branch)
            );
            if let Err(err) = self.run(&["api", "-X", "DELETE", &endpoint]) {
                tracing::warn!(%err, head_branch, "Merged PR but could not delete its branch");
            }
        }
        Ok(())
    }

    /// Checks out the PR branch in the working directory (`gh pr checkout`).
    ///
    /// # Errors
    ///
    /// Returns [`GhError`] when `gh` or Git fails (e.g. local changes would be overwritten).
    pub fn pr_checkout(&self, number: u64) -> Result<(), GhError> {
        self.run(&["pr", "checkout", &number.to_string()])?;
        Ok(())
    }

    /// Opens a PR for `head` against `base` and returns its URL.
    ///
    /// # Errors
    ///
    /// Returns [`GhError`] when `gh` fails.
    pub fn pr_create(
        &self,
        head: &str,
        base: &str,
        title: &str,
        body: &str,
    ) -> Result<String, GhError> {
        let out = self.run_with_stdin(
            &[
                "pr",
                "create",
                "--head",
                head,
                "--base",
                base,
                "--title",
                title,
                "--body-file",
                "-",
            ],
            body,
        )?;
        Ok(out
            .lines()
            .rev()
            .find(|line| line.starts_with("https://"))
            .unwrap_or_default()
            .trim()
            .to_owned())
    }
}

/// Percent-encodes a branch name for a REST path, keeping `/` (GitHub accepts it in refs).
pub(crate) fn encode_ref(branch: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(branch.len());
    for byte in branch.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'/') {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

fn require_text(body: &str, message: &str) -> Result<(), GhError> {
    if body.trim().is_empty() {
        Err(GhError::Invalid(message.to_owned()))
    } else {
        Ok(())
    }
}
