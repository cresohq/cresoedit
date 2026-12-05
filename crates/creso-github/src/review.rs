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
    fn prompt_names_the_pr_and_forbids_posting() {
        let prompt = review_prompt(7, "Fix", "main", "fix/x");
        assert!(prompt.contains("#7 \"Fix\" (fix/x → main)"));
        assert!(prompt.contains("Do not post anything"));
    }
}
