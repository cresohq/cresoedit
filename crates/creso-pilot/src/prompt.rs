//! Workflow prompt and its placeholders.

use crate::FinishMode;

/// Built-in workflow that works for any project.
pub const DEFAULT_WORKFLOW: &str = r"You are Creso Pilot's agent. Work on GitHub issue #{issue_number} of {repo} on your own: nobody will answer questions while you work.

Issue: #{issue_number} {issue_title}
{issue_url}

Setup (already done for you):
- You are in a Git worktree at {worktree} on branch `{branch}`, created from the latest `{base_branch}`. Work only here.
- Read the issue with `gh issue view {issue_number} --comments`.

Workflow:
1. Read the project's rules first: AGENTS.md, CLAUDE.md, CONTRIBUTING and README (whichever exist). Follow them; they win over this list.
2. If the issue leaves a product question open (scope, naming, user-visible behavior it does not describe), do not guess: post the question with `gh issue comment {issue_number}`, run `gh issue edit {issue_number} --add-label {blocked_label} --remove-label {working_label}`, and finish with `PILOT-RESULT: blocked`. Decide technical questions yourself.
3. Implement the issue with tests, staying inside its scope.
4. Run the project's checks (tests, linters, formatters, whatever the project uses) until they pass.
5. Review your own diff against `{base_branch}` like a strict reviewer and fix every real finding. Run the checks again.
6. Commit with a clear message that ends with `Closes #{issue_number}` and push the branch: `git push -u origin {branch}`.
7. {finish_steps}

When you are done, end your final message with exactly this report:

PILOT-RESULT: done | blocked | failed
PILOT-CHECKS: passed | failed
<!-- manual-test -->
## #{issue_number} {issue_title}
**What changed:** one or two sentences a user would notice.
1. Numbered steps to try the change in the app, each with what should happen.
<!-- /manual-test -->
";

/// The report the agent ends its final message with (the end of [`DEFAULT_WORKFLOW`]).
const REPORT_TEMPLATE: &str = r"PILOT-RESULT: done | blocked | failed
PILOT-CHECKS: passed | failed
<!-- manual-test -->
## #{issue_number} {issue_title}
**What changed:** one or two sentences a user would notice.
1. Numbered steps to try the change in the app, each with what should happen.
<!-- /manual-test -->
";

/// End of a prompt sent into an existing chat: finish the workflow and report.
const FINISH_AND_REPORT: &str = "Follow the workflow from your first message to the end: the project's checks until they pass, your own review, then commit and push the branch (`git push -u origin {branch}`). Then: {finish_steps}

Do not end your turn while work is still running in the background: wait for it and finish first. If you cannot finish the issue, say why and report `failed`.

When you are done, end your final message with exactly this report:

";

/// Sent into the chat of a failed run when the issue is retried: the agent finishes the work it
/// started and reports.
pub fn resume_prompt(reason: &str, ctx: &PromptContext<'_>) -> String {
    let template = format!(
        "Creso Pilot ended your run on issue #{{issue_number}} before it was finished: {reason}\n\n\
Finish the issue now. The worktree at {{worktree}} is on branch `{{branch}}` again. Committed work is there, but uncommitted changes from before may be gone: check `git status` and `git log` first and redo what is missing.\n\n\
{FINISH_AND_REPORT}{REPORT_TEMPLATE}"
    );
    expand_prompt(&template, ctx)
}

/// Sent into a chat that a usage limit interrupted when its provider runs again in the same
/// run: the agent checks the worktree, finishes the workflow, and reports.
pub fn limit_resume_prompt(ctx: &PromptContext<'_>) -> String {
    let template = format!(
        "Your run on issue #{{issue_number}} was interrupted because the usage limit was reached. You can work again now: continue where you stopped.\n\n\
The worktree at {{worktree}} on branch `{{branch}}` still holds your work, and another provider may have worked on the issue in the meantime: check `git status` and `git log` first and keep any useful work.\n\n\
{FINISH_AND_REPORT}{REPORT_TEMPLATE}"
    );
    expand_prompt(&template, ctx)
}

/// Prompt for a new chat when a failed issue is retried and its old chat cannot be continued.
pub fn retry_prompt(workflow: &str, reason: &str) -> String {
    format!(
        "A previous run on this issue ended before it was finished: {reason}\nContinue from the current state of the worktree: check `git status` and `git log` first and keep any useful work. Finish the whole workflow before you end your turn and do not leave work running in the background.\n\n{workflow}"
    )
}

/// Values substituted into the workflow prompt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptContext<'a> {
    /// Issue number.
    pub issue_number: u64,
    /// Issue title.
    pub issue_title: &'a str,
    /// Issue URL.
    pub issue_url: &'a str,
    /// `owner/name`.
    pub repo: &'a str,
    /// Base branch.
    pub base_branch: &'a str,
    /// Branch created for the issue.
    pub branch: &'a str,
    /// Worktree folder.
    pub worktree: &'a str,
    /// Finish mode.
    pub finish: FinishMode,
}

/// Placeholders documented in the settings, in display order.
pub const PLACEHOLDERS: [&str; 11] = [
    "{issue_number}",
    "{issue_title}",
    "{issue_url}",
    "{repo}",
    "{base_branch}",
    "{branch}",
    "{worktree}",
    "{finish_mode}",
    "{finish_steps}",
    "{blocked_label}",
    "{working_label}",
];

fn finish_steps(ctx: &PromptContext<'_>) -> String {
    match ctx.finish {
        FinishMode::OpenPr => format!(
            "Open a pull request against `{}` with `gh pr create --base {} --head {}`. Its body starts with `Closes #{}` and lists what changed, settings, risk, and manual test steps. Do not merge it.",
            ctx.base_branch, ctx.base_branch, ctx.branch, ctx.issue_number
        ),
        FinishMode::MergeIntoBase => format!(
            "Do not open a pull request and do not merge: once your checks pass and the branch is pushed, CresoEdit merges `{}` into `{}` for you.",
            ctx.branch, ctx.base_branch
        ),
    }
}

/// Replaces every placeholder in `template`.
#[expect(
    clippy::literal_string_with_formatting_args,
    reason = "the braces are prompt placeholders, not format arguments"
)]
pub fn expand_prompt(template: &str, ctx: &PromptContext<'_>) -> String {
    let number = ctx.issue_number.to_string();
    let finish_mode = match ctx.finish {
        FinishMode::OpenPr => format!("open a pull request against {}", ctx.base_branch),
        FinishMode::MergeIntoBase => format!("merge into {}", ctx.base_branch),
    };
    // `{finish_steps}` first: it contains other placeholders' values, never placeholders.
    template
        .replace("{finish_steps}", &finish_steps(ctx))
        .replace("{issue_number}", &number)
        .replace("{issue_title}", ctx.issue_title)
        .replace("{issue_url}", ctx.issue_url)
        .replace("{repo}", ctx.repo)
        .replace("{base_branch}", ctx.base_branch)
        .replace("{branch}", ctx.branch)
        .replace("{worktree}", ctx.worktree)
        .replace("{finish_mode}", &finish_mode)
        .replace("{blocked_label}", crate::BLOCKED_LABEL)
        .replace("{working_label}", crate::WORKING_LABEL)
}

/// Prompt sent to a fallback provider that takes over an issue.
pub fn takeover_prompt(workflow: &str, previous: &str, reason: &str) -> String {
    format!(
        "{previous} stopped working on this issue ({reason}). Continue from the current state of the worktree: check `git status` and `git log` first and keep any useful work.\n\n{workflow}"
    )
}

#[cfg(test)]
mod tests {
    use super::{
        DEFAULT_WORKFLOW, PromptContext, REPORT_TEMPLATE, expand_prompt, limit_resume_prompt,
        resume_prompt, retry_prompt, takeover_prompt,
    };
    use crate::FinishMode;

    fn ctx(finish: FinishMode) -> PromptContext<'static> {
        PromptContext {
            issue_number: 42,
            issue_title: "Add dark mode",
            issue_url: "https://github.com/o/r/issues/42",
            repo: "o/r",
            base_branch: "main",
            branch: "pilot/42-add-dark-mode",
            worktree: "/tmp/wt",
            finish,
        }
    }

    #[test]
    fn default_workflow_has_no_placeholders_left() {
        for finish in [FinishMode::OpenPr, FinishMode::MergeIntoBase] {
            let prompt = expand_prompt(DEFAULT_WORKFLOW, &ctx(finish));
            assert!(!prompt.contains('{'), "unexpanded placeholder in {prompt}");
            assert!(prompt.contains("issue #42 of o/r"));
            assert!(prompt.contains("/tmp/wt on branch `pilot/42-add-dark-mode`"));
            assert!(prompt.contains("--add-label agent:blocked --remove-label agent:working"));
        }
    }

    #[test]
    fn finish_mode_changes_the_last_step() {
        let pr = expand_prompt("{finish_steps} / {finish_mode}", &ctx(FinishMode::OpenPr));
        assert!(pr.contains("gh pr create --base main --head pilot/42-add-dark-mode"));
        assert!(pr.ends_with("open a pull request against main"));
        let merge = expand_prompt("{finish_steps}", &ctx(FinishMode::MergeIntoBase));
        assert!(merge.contains("CresoEdit merges `pilot/42-add-dark-mode` into `main`"));
    }

    #[test]
    fn takeover_mentions_the_previous_provider() {
        let prompt = takeover_prompt("WORKFLOW", "Codex", "usage limit reached");
        assert!(prompt.starts_with("Codex stopped working on this issue (usage limit reached)."));
        assert!(prompt.ends_with("WORKFLOW"));
    }

    #[test]
    fn the_default_workflow_ends_with_the_report() {
        assert!(DEFAULT_WORKFLOW.ends_with(REPORT_TEMPLATE));
    }

    #[test]
    fn resume_asks_to_finish_and_report() {
        for finish in [FinishMode::OpenPr, FinishMode::MergeIntoBase] {
            let prompt = resume_prompt("The agent did not report a result.", &ctx(finish));
            assert!(!prompt.contains('{'), "unexpanded placeholder in {prompt}");
            assert!(prompt.starts_with(
                "Creso Pilot ended your run on issue #42 before it was finished: The agent did not report a result."
            ));
            assert!(prompt.contains("/tmp/wt is on branch `pilot/42-add-dark-mode`"));
            assert!(prompt.contains("Do not end your turn while work is still running"));
            assert!(prompt.contains("PILOT-RESULT: done | blocked | failed"));
            assert!(prompt.contains("## #42 Add dark mode"));
        }
        let pr = resume_prompt("x", &ctx(FinishMode::OpenPr));
        assert!(pr.contains("gh pr create --base main --head pilot/42-add-dark-mode"));
    }

    #[test]
    fn limit_resume_names_the_limit_and_asks_to_report() {
        for finish in [FinishMode::OpenPr, FinishMode::MergeIntoBase] {
            let prompt = limit_resume_prompt(&ctx(finish));
            assert!(!prompt.contains('{'), "unexpanded placeholder in {prompt}");
            assert!(prompt.starts_with(
                "Your run on issue #42 was interrupted because the usage limit was reached."
            ));
            assert!(prompt.contains("check `git status` and `git log` first"));
            assert!(prompt.contains("git push -u origin pilot/42-add-dark-mode"));
            assert!(prompt.ends_with(&expand_prompt(REPORT_TEMPLATE, &ctx(finish))));
        }
    }

    #[test]
    fn retry_keeps_the_workflow_and_names_the_reason() {
        let prompt = retry_prompt("WORKFLOW", "No changes were committed.");
        assert!(prompt.starts_with(
            "A previous run on this issue ended before it was finished: No changes were committed."
        ));
        assert!(prompt.ends_with("WORKFLOW"));
    }
}
