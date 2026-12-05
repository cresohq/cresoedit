//! Agent review prompt and the PR comment its findings are posted as.

/// Hidden marker so the agent review comment can be recognized later.
pub const AGENT_REVIEW_MARKER: &str = "<!-- cresoedit:agent-review -->";

/// Built-in review prompt for providers without a `/review` command.
pub fn review_prompt(number: u64, title: &str, base: &str, head: &str) -> String {
    format!(
        "Review GitHub pull request #{number} \"{title}\" ({head} → {base}).\n\n\
         Read the change with `gh pr view {number}` and `gh pr diff {number}` (do not check out \
         or modify anything). Look for correctness bugs, security problems, missing tests, and \
         rule violations from the project's AGENTS.md / CLAUDE.md / CONTRIBUTING files.\n\n\
         Do not post anything to GitHub yourself. Finish with your findings as a Markdown list, \
         most severe first, each with the file and line and why it matters. If you find nothing, \
         say so in one sentence."
    )
}

/// What the agent needs to fix a failed merge.
#[derive(Debug, Clone, Copy)]
pub struct FixMerge<'a> {
    /// PR number.
    pub number: u64,
    /// PR title.
    pub title: &'a str,
    /// Head branch (on `origin`).
    pub head: &'a str,
    /// Base branch.
    pub base: &'a str,
    /// `gh pr merge` method flag (`--squash`, …).
    pub merge_flag: &'a str,
    /// Delete the head branch after merging.
    pub delete_branch: bool,
    /// The error `gh pr merge` printed.
    pub error: &'a str,
}

/// Prompt for an agent that fixes whatever blocked the merge and then merges the PR. It works
/// in a worktree on a local copy of the head branch.
pub fn fix_merge_prompt(fix: &FixMerge<'_>) -> String {
    let delete = if fix.delete_branch {
        " --delete-branch"
    } else {
        ""
    };
    format!(
        "Merging GitHub pull request #{number} \"{title}\" ({head} → {base}) failed:\n\n\
         ```\n{error}\n```\n\n\
         You are in a Git worktree with a local copy of `{head}`. Fix what blocks the merge:\n\
         1. Read the project's AGENTS.md / CLAUDE.md / CONTRIBUTING first and follow them.\n\
         2. For conflicts: `git fetch origin {base}` and `git merge origin/{base}`, resolve every \
         conflict keeping the intent of both sides, and commit the merge.\n\
         3. For failing checks or review requirements: fix the cause in the code if you can.\n\
         4. Run the project's checks (tests, linters, formatters) until they pass.\n\
         5. Push with `git push origin HEAD:{head}`.\n\
         6. Merge with `gh pr merge {number} {flag}{delete}`. If GitHub still refuses, explain \
         why and stop; do not force anything.\n\n\
         Finish with one line saying whether the PR is merged.",
        number = fix.number,
        title = fix.title,
        head = fix.head,
        base = fix.base,
        error = fix.error.trim(),
        flag = fix.merge_flag,
    )
}

/// Builds the review comment body posted to the PR, marked as written by an agent.
pub fn agent_review_body(provider: &str, findings: &str) -> String {
    let findings = findings.trim();
    let findings = if findings.is_empty() {
        "The agent reported no findings."
    } else {
        findings
    };
    format!(
        "{AGENT_REVIEW_MARKER}\n> 🤖 **Agent review** — written by {provider} in CresoEdit, not by a person.\n\n{findings}\n"
    )
}

#[cfg(test)]
mod tests {
    use super::{AGENT_REVIEW_MARKER, agent_review_body, review_prompt};

    #[test]
    fn body_is_marked_as_agent_written() {
        let body = agent_review_body("Codex", "  - bug in `a.rs:3`\n");
        assert!(body.starts_with(AGENT_REVIEW_MARKER));
        assert!(body.contains("written by Codex in CresoEdit"));
        assert!(body.contains("- bug in `a.rs:3`\n"));
    }

    #[test]
    fn empty_findings_say_so() {
        assert!(agent_review_body("Pi", " ").contains("no findings"));
    }

    #[test]
    fn fix_prompt_carries_the_error_and_merge_command() {
        let prompt = super::fix_merge_prompt(&super::FixMerge {
            number: 7,
            title: "Add x",
            head: "feature/x",
            base: "main",
            merge_flag: "--squash",
            delete_branch: true,
            error: " not mergeable: conflicts \n",
        });
        assert!(prompt.contains("```\nnot mergeable: conflicts\n```"));
        assert!(prompt.contains("git push origin HEAD:feature/x"));
        assert!(prompt.contains("gh pr merge 7 --squash --delete-branch"));
    }

    #[test]
    fn prompt_names_the_pr_and_forbids_posting() {
        let prompt = review_prompt(7, "Fix", "main", "fix/x");
        assert!(prompt.contains("#7 \"Fix\" (fix/x → main)"));
        assert!(prompt.contains("Do not post anything"));
    }
}
