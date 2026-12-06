//! Recreating a Pilot worktree when the chat of a finished run is continued.
//!
//! The Pilot removes an issue's worktree when the run ends, but the chat stays and remembers that
//! folder. Replying to the chat recreates the worktree at the same path: the agent CLI keeps its
//! history per folder, so the conversation resumes, and the agent gets a real checkout again.

use std::path::Path;

use crate::naming::issue_branch_name;
use crate::store::PilotStore;

/// Pilot folder a chat ran in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PilotWorktree {
    /// `worktrees/issue-<number>`: an issue run.
    Issue(u64),
    /// `pr-worktrees/pr-<number>`: an agent fixing a pull request.
    PullRequest(u64),
}

impl PilotStore {
    /// Which Pilot worktree `path` is, if it is one of this project's.
    pub fn worktree_of(&self, path: &Path) -> Option<PilotWorktree> {
        let parent = path.parent()?;
        let name = path.file_name()?.to_str()?;
        if parent == self.worktrees_dir() {
            name.strip_prefix("issue-")?
                .parse()
                .ok()
                .map(PilotWorktree::Issue)
        } else if parent == self.pr_worktrees_dir() {
            name.strip_prefix("pr-")?
                .parse()
                .ok()
                .map(PilotWorktree::PullRequest)
        } else {
            None
        }
    }
}

/// How to recreate an issue worktree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssueRestore {
    /// Branch the worktree checks out.
    pub branch: String,
    /// Where the branch starts.
    pub start_point: String,
    /// Branch on the remote to fetch first, if any.
    pub fetch: Option<String>,
}

/// Picks the issue's own branch while it still exists (local first, then on `remote`), else a
/// new issue branch from `base` on `remote`.
///
/// `branches` are short names as Git lists them (`pilot/7-x`, `origin/pilot/7-x`).
pub fn plan_issue_restore(
    number: u64,
    chat_title: &str,
    branches: &[&str],
    remote: &str,
    base: &str,
) -> IssueRestore {
    let remote_prefix = format!("{remote}/");
    if let Some(local) = branches
        .iter()
        .find(|name| !name.starts_with(&remote_prefix) && is_issue_branch(name, number))
    {
        return IssueRestore {
            branch: (*local).to_owned(),
            start_point: (*local).to_owned(),
            fetch: None,
        };
    }
    if let Some(pushed) = branches
        .iter()
        .filter_map(|name| name.strip_prefix(&remote_prefix))
        .find(|name| is_issue_branch(name, number))
    {
        return IssueRestore {
            branch: pushed.to_owned(),
            start_point: format!("{remote_prefix}{pushed}"),
            fetch: Some(pushed.to_owned()),
        };
    }
    let title = crate::naming::title_from_chat(chat_title, number).unwrap_or_default();
    IssueRestore {
        branch: issue_branch_name(number, title),
        start_point: format!("{remote_prefix}{base}"),
        fetch: Some(base.to_owned()),
    }
}

/// `true` for the branch [`issue_branch_name`] gives issue `number`, whatever its title.
fn is_issue_branch(name: &str, number: u64) -> bool {
    name.strip_prefix(&format!("pilot/{number}"))
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
}

#[cfg(test)]
mod tests;
