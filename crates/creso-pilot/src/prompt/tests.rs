use super::{
    DEFAULT_WORKFLOW, PromptContext, REPORT_TEMPLATE, conflict_prompt, continue_takeover_prompt,
    expand_prompt, limit_resume_prompt, resume_prompt, retry_prompt, takeover_prompt,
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
fn default_workflow_reviews_before_running_full_checks() {
    let scoped_idx = DEFAULT_WORKFLOW.find("fast checks scoped to what you changed");
    let review_idx = DEFAULT_WORKFLOW.find("Review your own diff against `{base_branch}`");
    let full_checks_idx = DEFAULT_WORKFLOW.find("Run the project's full checks");
    let commit_idx = DEFAULT_WORKFLOW.find("Commit with a clear message");

    assert!(scoped_idx.is_some(), "missing scoped fast checks guidance");
    assert!(review_idx.is_some(), "missing diff review step");
    assert!(full_checks_idx.is_some(), "missing full checks step");
    assert!(commit_idx.is_some(), "missing commit step");
    assert!(scoped_idx < review_idx);
    assert!(review_idx < full_checks_idx);
    assert!(full_checks_idx < commit_idx);
    assert!(DEFAULT_WORKFLOW.contains("they win over this list"));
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
fn manual_checks_are_optional_on_fresh_and_continued_runs() {
    assert!(DEFAULT_WORKFLOW.ends_with(REPORT_TEMPLATE));
    let context = ctx(FinishMode::OpenPr);
    for prompt in [
        expand_prompt(DEFAULT_WORKFLOW, &context),
        resume_prompt("interrupted", &context),
        limit_resume_prompt(&context),
        continue_takeover_prompt("Codex", "usage limit reached", &context),
        conflict_prompt(&context),
    ] {
        assert!(prompt.contains("clicking through the app when useful"));
        assert!(prompt.contains("No category of change automatically requires user testing"));
        assert!(prompt.contains("Never ask the user to repeat a verified check"));
        assert!(prompt.contains("Omit the entire block"));
        assert!(prompt.contains("manual test steps only for checks that still require a human"));
    }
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
        let review_idx = prompt.find("review your own diff against `main`");
        let full_checks_idx = prompt.find("run the project's full checks once until they pass");
        assert!(review_idx.is_some() && full_checks_idx.is_some());
        assert!(review_idx < full_checks_idx);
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
        let review_idx = prompt.find("review your own diff against `main`");
        let full_checks_idx = prompt.find("run the project's full checks once until they pass");
        assert!(review_idx.is_some() && full_checks_idx.is_some());
        assert!(review_idx < full_checks_idx);
    }
}

#[test]
fn continue_takeover_names_the_stopped_provider_and_repeats_finish_and_report_rules() {
    for finish in [FinishMode::OpenPr, FinishMode::MergeIntoBase] {
        let prompt = continue_takeover_prompt("Codex", "usage limit reached", &ctx(finish));
        assert!(!prompt.contains('{'), "unexpanded placeholder in {prompt}");
        assert!(
            prompt.starts_with("Codex stopped working on issue #42 (usage limit reached)."),
            "{prompt}"
        );
        assert!(prompt.contains("/tmp/wt on branch `pilot/42-add-dark-mode`"));
        assert!(prompt.contains("check `git status` and `git log` first"));
        assert!(prompt.contains("git push -u origin pilot/42-add-dark-mode"));
        assert!(prompt.contains("PILOT-RESULT: done | blocked | failed"));
        assert!(prompt.contains("PILOT-CHECKS: passed | failed"));
        assert!(prompt.contains("<!-- manual-test -->"));
        assert!(prompt.ends_with(&expand_prompt(REPORT_TEMPLATE, &ctx(finish))));
        let review_idx = prompt.find("review your own diff against `main`");
        let full_checks_idx = prompt.find("run the project's full checks once until they pass");
        assert!(review_idx.is_some() && full_checks_idx.is_some());
        assert!(review_idx < full_checks_idx);
    }
    let pr = continue_takeover_prompt("Claude Code", "crashed", &ctx(FinishMode::OpenPr));
    assert!(pr.contains("gh pr create --base main --head pilot/42-add-dark-mode"));
}

#[test]
fn retry_keeps_the_workflow_and_names_the_reason() {
    let prompt = retry_prompt("WORKFLOW", "No changes were committed.");
    assert!(prompt.starts_with(
        "A previous run on this issue ended before it was finished: No changes were committed."
    ));
    assert!(prompt.ends_with("WORKFLOW"));
}

#[test]
fn conflict_prompt_asks_to_rebase_check_push_and_report() {
    for finish in [FinishMode::OpenPr, FinishMode::MergeIntoBase] {
        let prompt = conflict_prompt(&ctx(finish));
        assert!(!prompt.contains('{'), "unexpanded placeholder in {prompt}");
        assert!(prompt.starts_with(
            "Creso Pilot could not merge `main` into `pilot/42-add-dark-mode`: other Creso Pilot runs merged"
        ));
        assert!(prompt.contains("worktree at /tmp/wt"));
        assert!(prompt.contains("rebase onto `origin/main`"));
        assert!(prompt.contains("keep the other runs' changes and your own"));
        assert!(prompt.contains("quick checks scoped to what changed"));
        assert!(prompt.contains("git push --force-with-lease origin pilot/42-add-dark-mode"));
        assert!(prompt.ends_with(&expand_prompt(REPORT_TEMPLATE, &ctx(finish))));
    }
    let merge = conflict_prompt(&ctx(FinishMode::MergeIntoBase));
    assert!(merge.contains("CresoEdit merges `pilot/42-add-dark-mode` into `main`"));
}
