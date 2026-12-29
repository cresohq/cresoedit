//! Workflow prompt and its placeholders.

use crate::FinishMode;

// Keep the built-in workflow and every continuation on the same reporting rules.
macro_rules! report_template {
    () => {
        r"Choose checks for this issue based on what changed and what could go wrong. Perform them yourself, including clicking through the app when useful. Summarize what you verified and how before the report. Never ask the user to repeat a verified check.

Decide case by case whether any remaining uncertainty needs a person. No category of change automatically requires user testing. If an agent could do the check with the available tools, do it now.

End your final message with these two lines, choosing one value per line:

PILOT-RESULT: done | blocked | failed
PILOT-CHECKS: passed | failed

Only for a completed issue with checks that still require a human, append the following block. Omit the entire block, including both markers, if nothing remains.
<!-- manual-test -->
## #{issue_number} {issue_title}
**Why this needs a person:** explain what you could not verify and why.
1. List only the remaining steps and the expected result of each.
<!-- /manual-test -->
"
    };
}

/// Built-in workflow that works for any project.
pub const DEFAULT_WORKFLOW: &str = concat!(
    r"You are Creso Pilot's agent. Work on GitHub issue #{issue_number} of {repo} on your own: nobody will answer questions while you work.

Issue: #{issue_number} {issue_title}
{issue_url}

Setup (already done for you):
- You are in a Git worktree at {worktree} on branch `{branch}`, created from the latest `{base_branch}`. Work only here.
- Read the issue with `gh issue view {issue_number} --comments`.

Workflow:
1. Read the project's rules first: AGENTS.md, CLAUDE.md, CONTRIBUTING and README (whichever exist). Follow them; they win over this list (including any check order or quick check mode they define).
2. If the issue leaves a product question open (scope, naming, user-visible behavior it does not describe), do not guess: post the question with `gh issue comment {issue_number}`, run `gh issue edit {issue_number} --add-label {blocked_label} --remove-label {working_label}`, and finish with `PILOT-RESULT: blocked`. Decide technical questions yourself.
3. Implement the issue with tests, staying inside its scope. While implementing, run fast checks scoped to what you changed (affected packages, related tests, linters on changed files), if the project offers them.
4. Review your own diff against `{base_branch}` like a strict reviewer and fix every real finding.
5. Run the project's full checks (tests, linters, formatters, whatever the project uses) once. Fix any failures and rerun until they pass.
6. Commit with a clear message that ends with `Closes #{issue_number}` and push the branch: `git push -u origin {branch}`.
7. {finish_steps}

",
    report_template!()
);

/// The report the agent ends its final message with (the end of [`DEFAULT_WORKFLOW`]).
const REPORT_TEMPLATE: &str = report_template!();

/// End of a prompt sent into an existing chat: finish the workflow and report.
const FINISH_AND_REPORT: &str = "Follow the workflow from your first message to the end: finish the implementation, review your own diff against `{base_branch}` and fix every real finding, run the project's full checks once until they pass, then commit and push the branch (`git push -u origin {branch}`). Then: {finish_steps}

Do not end your turn while work is still running in the background: wait for it and finish first. If you cannot finish the issue, say why and report `failed`.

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

/// Sent into the chat of a run whose branch conflicts with the base branch.
///
/// Other Pilot runs merged into the base branch first: the agent brings the branch up to date,
/// resolves the conflicts, checks, pushes, and reports again.
pub fn conflict_prompt(ctx: &PromptContext<'_>) -> String {
    let template = format!(
        "Creso Pilot could not merge `{{base_branch}}` into `{{branch}}`: other Creso Pilot runs merged into `{{base_branch}}` while you worked, and their changes conflict with yours.\n\n\
Bring your branch up to date in the worktree at {{worktree}}:\n\
1. Run `git fetch origin {{base_branch}}` and rebase onto `origin/{{base_branch}}` (merge `origin/{{base_branch}}` instead if a rebase gets out of hand).\n\
2. Resolve every conflict so that both sides keep working: keep the other runs' changes and your own. Never drop one side just to make a conflict go away.\n\
3. Run the project's quick checks scoped to what changed (its full checks if it has no quick mode) and fix any failures.\n\
4. Push the branch: `git push --force-with-lease origin {{branch}}` after a rebase, `git push origin {{branch}}` after a merge.\n\
5. Then: {{finish_steps}}\n\n\
Do not end your turn while work is still running in the background: wait for it and finish first. If you cannot resolve the conflicts, say why and report `failed`.\n\n\
{REPORT_TEMPLATE}"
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
            "Open a pull request against `{}` with `gh pr create --base {} --head {}`. Its body starts with `Closes #{}` and lists what changed, settings, risk, and what you verified. Include manual test steps only for checks that still require a human. Do not merge it.",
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

/// Sent into an existing chat when another provider entry takes over after `previous` stopped.
///
/// States why the previous provider stopped (`reason`), asks to check the worktree, and repeats
/// the finish and reporting rules in case the history handoff trimmed the original workflow
/// message.
pub fn continue_takeover_prompt(previous: &str, reason: &str, ctx: &PromptContext<'_>) -> String {
    let rest = expand_prompt(
        &format!(
            "The worktree at {{worktree}} on branch `{{branch}}` holds the work so far: \
check `git status` and `git log` first and keep any useful work.\n\n\
{FINISH_AND_REPORT}{REPORT_TEMPLATE}"
        ),
        ctx,
    );
    format!(
        "{previous} stopped working on issue #{} ({reason}). Continue from the current state of the worktree.\n\n{rest}",
        ctx.issue_number
    )
}

/// Prompt sent to a fallback provider that takes over an issue in a new chat.
pub fn takeover_prompt(workflow: &str, previous: &str, reason: &str) -> String {
    format!(
        "{previous} stopped working on this issue ({reason}). Continue from the current state of the worktree: check `git status` and `git log` first and keep any useful work.\n\n{workflow}"
    )
}

#[cfg(test)]
mod tests;
