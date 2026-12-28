//! The routine's own worktree (background executor only). Like a Pilot issue, each run starts
//! from the latest base branch on a new branch; the previous run's worktree folder is replaced,
//! its commits stay on its branch. The user's checkout is never touched.

use std::fs;
use std::path::PathBuf;

use creso_git::GitRepo;
use creso_github::GhCli;

const REMOTE: &str = "origin";

/// Inputs of [`prepare`].
pub(super) struct PrepareWorktree {
    pub(super) project: PathBuf,
    pub(super) worktree: PathBuf,
    pub(super) branch: String,
    /// Creso Pilot's base branch setting (`None` = the repository's default branch).
    pub(super) base: Option<String>,
    /// Finds the default branch when no base branch is set.
    pub(super) gh: Option<GhCli>,
}

/// Creates the worktree from the latest base branch (from `HEAD` when the repository has no
/// known base branch on its remote).
#[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
pub(super) fn prepare(input: &PrepareWorktree) -> Result<(), String> {
    let repo = GitRepo::discover(&input.project)
        .map_err(|err| tr!("routines.worktree.the_project_is_not_a_git", err))?;
    let base = input
        .base
        .clone()
        .filter(|base| !base.trim().is_empty())
        .or_else(|| {
            let gh = input.gh.as_ref()?;
            gh.repo_info()
                .inspect_err(|err| {
                    tracing::warn!(%err, "A routine starts from the branch that is checked out");
                })
                .ok()
                .map(|repo| repo.default_branch)
        })
        .filter(|base| !base.trim().is_empty());
    let start_point = match base {
        Some(base) => {
            repo.fetch_branch(REMOTE, &base)
                .map_err(|err| tr!("routines.worktree.could_not_fetch", base, err))?;
            format!("{REMOTE}/{base}")
        }
        None => String::from("HEAD"),
    };
    if let Err(err) = repo.remove_worktree(&input.worktree) {
        tracing::debug!(%err, "Removing the routine worktree through git failed");
    }
    if input.worktree.exists() {
        fs::remove_dir_all(&input.worktree).map_err(|err| err.to_string())?;
    }
    if let Some(parent) = input.worktree.parent() {
        fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    }
    repo.add_worktree(&input.worktree, &input.branch, &start_point)
        .map_err(|err| tr!("routines.worktree.could_not_create_the_worktree", err))?;
    Ok(())
}

#[cfg(test)]
mod tests;
