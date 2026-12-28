//! Recreates a Pilot worktree when a chat that ran in it is continued after the run ended.
//!
//! Which branch to check out is decided by [`creso_pilot::plan_issue_restore`]; this module only
//! runs Git and `gh` on the session's background thread.

use std::fs;
use std::path::{Path, PathBuf};

use creso_agents::CwdRestore;
use creso_git::GitRepo;
use creso_github::GhCli;
use creso_kit::App;
use creso_pilot::{PilotStore, PilotWorktree, plan_issue_restore};

use creso_ui_shared::gh_status::SharedGhStatus;

const REMOTE: &str = "origin";

/// Recreates a pull request worktree on the agent's background thread.
pub type PreparePullRequestWorktree = fn(&Path, &Path, u64, &str) -> Result<PathBuf, String>;

/// Hook that recreates `cwd` when it is one of `project`'s Pilot worktrees; `None` for any other
/// folder. Only computes paths: the hook itself runs when the chat's CLI starts.
pub fn chat_cwd_restore(
    project: &Path,
    cwd: &Path,
    chat_title: &str,
    prepare_pr_worktree: PreparePullRequestWorktree,
    cx: &App,
) -> Option<CwdRestore> {
    if cwd == project {
        return None;
    }
    let store = PilotStore::for_project(project);
    let worktree = store.worktree_of(cwd)?;
    let gh = SharedGhStatus::cached(cx)
        .and_then(|status| status.ready_binary())
        .map(|binary| GhCli::new(binary.to_path_buf(), Some(project.to_path_buf())));
    let restore = Restore {
        project: project.to_path_buf(),
        store,
        chat_title: chat_title.to_owned(),
        prepare_pr_worktree,
        gh,
    };
    Some(CwdRestore::new(move |path| restore.run(worktree, path)))
}

struct Restore {
    project: PathBuf,
    store: PilotStore,
    chat_title: String,
    prepare_pr_worktree: PreparePullRequestWorktree,
    gh: Option<GhCli>,
}

impl Restore {
    fn run(&self, worktree: PilotWorktree, path: &Path) -> Result<(), String> {
        let repo = GitRepo::discover(&self.project).map_err(|err| err.to_string())?;
        match worktree {
            PilotWorktree::Issue(number) => self.restore_issue(&repo, number, path),
            PilotWorktree::PullRequest(number) => {
                let gh = self.gh()?;
                let head = gh
                    .pr_detail(number)
                    .map_err(|err| tr!("pilot.restore.could_not_look_up_pr", number, err))?
                    .summary
                    .head;
                let dir = path.parent().unwrap_or(path);
                (self.prepare_pr_worktree)(&self.project, dir, number, &head).map(|_| ())
            }
        }
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "runs on the agent session thread"
    )]
    fn restore_issue(&self, repo: &GitRepo, number: u64, path: &Path) -> Result<(), String> {
        let branches = repo.branches().map_err(|err| err.to_string())?;
        let names: Vec<&str> = branches.iter().map(|b| b.name.as_str()).collect();
        let base = self.base_branch();
        let plan = plan_issue_restore(number, &self.chat_title, &names, REMOTE, &base);
        if let Some(branch) = plan.fetch.as_deref() {
            repo.fetch_branch(REMOTE, branch)
                .map_err(|err| tr!("pilot.shared.could_not_fetch_2", branch, err))?;
        }
        // Drops Git's record of the removed worktree so the path can be used again.
        let _ = repo.remove_worktree(path);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|err| err.to_string())?;
        }
        repo.add_worktree(path, &plan.branch, &plan.start_point)
            .map_err(|err| tr!("pilot.shared.could_not_create_the_worktree", err))?;
        tracing::info!(
            issue = number,
            branch = %plan.branch,
            start = %plan.start_point,
            "Recreated the Pilot worktree of a continued chat"
        );
        Ok(())
    }

    /// The Pilot's base branch: its setting, else the repository's default branch.
    fn base_branch(&self) -> String {
        self.store
            .load_settings()
            .inspect_err(|err| tracing::warn!(%err, "Could not read the Pilot's base branch"))
            .ok()
            .flatten()
            .and_then(|settings| settings.base_branch)
            .filter(|branch| !branch.trim().is_empty())
            .or_else(|| {
                let gh = self.gh.as_ref()?;
                gh.repo_info()
                    .inspect_err(|err| tracing::warn!(%err, "Assuming the base branch main"))
                    .ok()
                    .map(|repo| repo.default_branch)
            })
            .unwrap_or_else(|| String::from("main"))
    }

    fn gh(&self) -> Result<&GhCli, String> {
        self.gh
            .as_ref()
            .ok_or_else(|| String::from(tr!("pilot.shared.the_github_cli_gh_is_not")))
    }
}

#[cfg(test)]
mod tests;
