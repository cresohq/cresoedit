use creso_github::RepoInfo;

use super::{base_branch, base_fetch_error};

fn repo(default_branch: &str) -> RepoInfo {
    RepoInfo {
        name_with_owner: String::from("o/r"),
        default_branch: default_branch.to_owned(),
    }
}

#[test]
fn base_prefers_the_setting_then_the_default_branch() {
    assert_eq!(
        base_branch(Some("nightshift"), Some(&repo("main"))),
        "nightshift"
    );
    assert_eq!(base_branch(Some("  "), Some(&repo("develop"))), "develop");
    assert_eq!(base_branch(None, Some(&repo(""))), "main");
    assert_eq!(base_branch(None, None), "main");
}

#[test]
fn unpushed_base_gets_a_clear_message() {
    let missing = base_fetch_error(
        "nightshift",
        "git fetch failed: fatal: couldn't find remote ref nightshift",
    );
    assert_eq!(
        missing,
        "The base branch nightshift is not on origin. Push it, then press Play again."
    );
    let offline = base_fetch_error("main", "Could not resolve host");
    assert!(offline.starts_with("Could not fetch the base branch main"));
}

/// Runs [`super::finish_issue`] in real repositories against a stand-in for `gh`.
#[cfg(unix)]
mod finish {
    use std::fs;
    use std::path::Path;

    use creso_github::{GhCli, IssueState, IssueSummary};
    use creso_pilot::{FinishMode, MergedRemoteBranch, ResultKind};

    use super::super::{Finish, FinishOutcome, Finished, finish_issue};
    use crate::pilot::prepare::tests::{fake_gh, git, setup};
    use crate::pilot::prepare::{Checkout, prepare_checkout};

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    const DONE: &str = "PILOT-RESULT: done\nPILOT-CHECKS: passed";

    /// `gh` answers for an issue without a PR; comments are logged with their text.
    const GH: &str = r#""issue view") echo '{"number":7,"state":"OPEN","labels":[{"name":"agent:working"}]}' ;;
"pr list") echo '[]' ;;
"pr create") echo 'https://github.com/o/r/pull/9' ;;
"issue comment") cat >> "$(dirname "$0")/log"; echo >> "$(dirname "$0")/log" ;;"#;

    /// The prepared worktree of issue #7 with one commit of the agent.
    fn worked_on(root: &Path) -> Result<Checkout, Box<dyn std::error::Error>> {
        let checkout = setup(root)?;
        for (key, value) in [
            ("user.name", "Test"),
            ("user.email", "test@example.invalid"),
            ("commit.gpgsign", "false"),
        ] {
            git(&checkout.project, &["config", key, value])?;
        }
        prepare_checkout(&checkout)?;
        commit(&checkout.worktree, "agent work\n")?;
        Ok(checkout)
    }

    fn commit(dir: &Path, text: &str) -> TestResult {
        fs::write(dir.join("done.txt"), text)?;
        git(dir, &["add", "done.txt"])?;
        git(dir, &["commit", "--quiet", "-m", "work"])?;
        Ok(())
    }

    /// Another run merges its own `done.txt` into `main` on the remote.
    fn other_run_merges(root: &Path) -> TestResult {
        let other = root.join("other");
        git(
            root,
            &[
                "clone",
                "--quiet",
                "--branch",
                "main",
                "origin.git",
                "other",
            ],
        )?;
        commit(&other, "other work\n")?;
        git(&other, &["push", "--quiet", "origin", "HEAD:main"])?;
        Ok(())
    }

    fn input(checkout: &Checkout, gh: GhCli, mode: FinishMode) -> Finish {
        Finish {
            project: checkout.project.clone(),
            gh: Some(gh),
            issue: IssueSummary {
                number: checkout.issue,
                title: String::from("Add x"),
                body: String::new(),
                labels: Vec::new(),
                created_at: String::new(),
                url: String::from("https://github.com/o/r/issues/7"),
                state: IssueState::Open,
            },
            base: checkout.base.clone(),
            branch: checkout.branch.clone(),
            worktree: checkout.worktree.clone(),
            mode,
            merged_remote_branch: MergedRemoteBranch::default(),
            final_text: String::from(DONE),
            provider: None,
            chat_id: None,
        }
    }

    fn ended(input: &Finish) -> Result<Finished, &'static str> {
        match finish_issue(input) {
            FinishOutcome::Done(finished) => Ok(finished),
            FinishOutcome::MergeConflict => Err("unexpected merge conflict"),
        }
    }

    /// The calls that change something on GitHub, and the comments.
    fn changes(root: &Path) -> Result<Vec<String>, std::io::Error> {
        Ok(fs::read_to_string(root.join("log"))?
            .lines()
            .filter(|line| !line.starts_with("issue view") && !line.starts_with("pr list"))
            .map(ToOwned::to_owned)
            .collect())
    }

    #[test]
    fn merged_work_is_on_the_base_and_the_issue_is_closed() -> TestResult {
        let root = tempfile::tempdir()?;
        let checkout = worked_on(root.path())?;
        let gh = fake_gh(root.path(), GH)?;

        let result = ended(&input(&checkout, gh, FinishMode::MergeIntoBase))?.result;

        assert_eq!(result.kind, ResultKind::Merged);
        assert_eq!(result.detail, "Merged into main.");
        assert_eq!(
            git(&root.path().join("origin.git"), &["show", "main:done.txt"])?,
            "agent work"
        );
        assert_eq!(
            changes(root.path())?,
            [
                "issue comment 7 --body-file -",
                "Merged into `main` by Creso Pilot.",
                "issue close 7 --reason completed",
                "issue edit 7 --remove-label agent:working",
            ]
        );
        assert!(!checkout.worktree.exists());
        let branches = git(&checkout.project, &["branch", "--list", &checkout.branch])?;
        assert_eq!(branches, "");
        Ok(())
    }

    #[test]
    fn a_merge_counts_when_the_issue_cannot_be_closed() -> TestResult {
        let root = tempfile::tempdir()?;
        let checkout = worked_on(root.path())?;
        let arms = format!("{GH}\n\"issue close\") echo 'no permission' >&2; exit 1 ;;");
        let gh = fake_gh(root.path(), &arms)?;

        let result = ended(&input(&checkout, gh, FinishMode::MergeIntoBase))?.result;

        assert_eq!(result.kind, ResultKind::Merged);
        assert!(
            result
                .detail
                .starts_with("Merged into main. The issue is still open: ")
                && result.detail.contains("no permission"),
            "{}",
            result.detail
        );
        assert!(!checkout.worktree.exists());
        Ok(())
    }

    #[test]
    fn the_merged_branch_is_deleted_on_the_remote_when_asked() -> TestResult {
        // An agent may have pushed its branch; one that was never pushed counts as deleted.
        for pushed in [true, false] {
            let root = tempfile::tempdir()?;
            let checkout = worked_on(root.path())?;
            if pushed {
                git(&checkout.worktree, &["push", "--quiet", "origin", "HEAD"])?;
            }
            let gh = fake_gh(root.path(), GH)?;
            let mut input = input(&checkout, gh, FinishMode::MergeIntoBase);
            input.merged_remote_branch = MergedRemoteBranch::Delete;

            let result = ended(&input)?.result;

            assert_eq!(result.kind, ResultKind::Merged);
            assert_eq!(result.detail, "Merged into main.", "pushed: {pushed}");
            let origin = root.path().join("origin.git");
            let branches = git(&origin, &["branch", "--format=%(refname:short)"])?;
            assert_eq!(branches, "main", "pushed: {pushed}");
        }
        Ok(())
    }

    #[test]
    fn a_merge_conflict_changes_nothing() -> TestResult {
        let root = tempfile::tempdir()?;
        let checkout = worked_on(root.path())?;
        let tip = git(&checkout.worktree, &["rev-parse", "HEAD"])?;
        other_run_merges(root.path())?;
        let gh = fake_gh(root.path(), GH)?;

        let outcome = finish_issue(&input(&checkout, gh, FinishMode::MergeIntoBase));

        assert!(matches!(outcome, FinishOutcome::MergeConflict));
        assert_eq!(changes(root.path())?, Vec::<String>::new());
        // The agent resolves it in the same worktree, which is not left in the middle of a merge.
        assert_eq!(git(&checkout.worktree, &["rev-parse", "HEAD"])?, tip);
        assert_eq!(git(&checkout.worktree, &["status", "--porcelain"])?, "");
        assert_eq!(
            git(&root.path().join("origin.git"), &["show", "main:done.txt"])?,
            "other work"
        );
        Ok(())
    }

    #[test]
    fn opening_a_pr_pushes_the_issue_branch() -> TestResult {
        let root = tempfile::tempdir()?;
        let checkout = worked_on(root.path())?;
        let gh = fake_gh(root.path(), GH)?;

        let result = ended(&input(&checkout, gh, FinishMode::OpenPr))?.result;

        assert_eq!(result.kind, ResultKind::PrOpen);
        assert_eq!(result.url.as_deref(), Some("https://github.com/o/r/pull/9"));
        let pushed = format!("{}:done.txt", checkout.branch);
        assert_eq!(
            git(&root.path().join("origin.git"), &["show", &pushed])?,
            "agent work"
        );
        assert!(!checkout.worktree.exists());
        Ok(())
    }

    #[test]
    fn a_failed_push_keeps_the_commits_and_says_why() -> TestResult {
        let root = tempfile::tempdir()?;
        let checkout = worked_on(root.path())?;
        let gh = fake_gh(root.path(), GH)?;
        fs::rename(root.path().join("origin.git"), root.path().join("gone.git"))?;

        let result = ended(&input(&checkout, gh, FinishMode::OpenPr))?.result;

        assert_eq!(result.kind, ResultKind::Failed);
        assert!(
            result.detail.starts_with("Could not push pilot/7-add-x: "),
            "{}",
            result.detail
        );
        let kept = format!("{}:done.txt", checkout.branch);
        assert_eq!(git(&checkout.project, &["show", &kept])?, "agent work");
        Ok(())
    }

    #[test]
    fn an_unreadable_worktree_fails_the_issue_with_the_reason() -> TestResult {
        let root = tempfile::tempdir()?;
        let checkout = worked_on(root.path())?;
        fs::remove_dir_all(&checkout.worktree)?;
        let gh = fake_gh(root.path(), GH)?;

        let result = ended(&input(&checkout, gh, FinishMode::OpenPr))?.result;

        assert_eq!(result.kind, ResultKind::Failed);
        assert!(
            result
                .detail
                .starts_with("Could not check the agent's commits: "),
            "{}",
            result.detail
        );
        let changes = changes(root.path())?;
        assert!(
            changes.contains(&String::from(
                "issue edit 7 --add-label agent:failed --remove-label agent:working"
            )),
            "{changes:?}"
        );
        assert!(
            changes
                .iter()
                .any(|line| line.contains("Could not check the agent's commits: ")),
            "{changes:?}"
        );
        // The commits stay on the local branch for a retry.
        let kept = format!("{}:done.txt", checkout.branch);
        assert_eq!(git(&checkout.project, &["show", &kept])?, "agent work");
        Ok(())
    }
}
