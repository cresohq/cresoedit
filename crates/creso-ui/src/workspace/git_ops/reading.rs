//! What one Git refresh read, and what to say when Git could not answer.

use std::collections::BTreeMap;

use creso_core::GitProfile;
use creso_git::{GitError, GitIdentity, GitRepo, RefsOverview, RepoSummary};

use crate::git_panel::submodules::SubmoduleRefreshSnapshot;
use crate::workspace::CresoWorkspace;
use crate::workspace::git_submodules::collect_submodule_snapshots;
use crate::workspace::read_failure::{failure_news, show_failure_news};
use crate::workspace::state::GitWorkspaceState;

/// Everything the Git panel shows, as a refresh found it.
pub(super) struct GitReading {
    /// `None` when the status could not be read.
    pub(super) summary: Option<RepoSummary>,
    pub(super) refs: RefsOverview,
    pub(super) identity: Option<GitIdentity>,
    pub(super) submodules: Vec<SubmoduleRefreshSnapshot>,
    /// Why some of the parts above are missing.
    pub(super) problem: Option<String>,
}

impl GitReading {
    /// Reads what belongs to `summary`. Runs on the background executor.
    pub(super) fn complete(
        repo: &GitRepo,
        summary: Result<RepoSummary, GitError>,
        profiles: &[GitProfile],
        bindings: &BTreeMap<String, String>,
        known_submodules: &[GitRepo],
    ) -> Self {
        let refs = repo.refs_overview();
        let (submodules, submodule_problem) = collect_submodule_snapshots(
            repo,
            summary.as_ref().ok(),
            profiles,
            bindings,
            known_submodules,
        );
        let problem = summary
            .as_ref()
            .err()
            .map(ToString::to_string)
            .or_else(|| refs.problem.clone())
            .or(submodule_problem);
        Self {
            summary: summary.ok(),
            identity: repo.identity().ok(),
            refs,
            submodules,
            problem,
        }
    }

    /// Fills what could not be read with what is shown now: old entries are closer to the truth
    /// than none.
    pub(super) fn keep_shown(&mut self, shown: &GitWorkspaceState) {
        if self.identity.is_none() {
            self.identity.clone_from(&shown.identity);
        }
        if self.refs.problem.is_none() {
            return;
        }
        if self.refs.branches.is_empty() {
            self.refs.branches.clone_from(&shown.branches);
        }
        if self.refs.history.is_empty() {
            self.refs.history.clone_from(&shown.history);
        }
        if self.refs.stashes.is_empty() {
            self.refs.stashes.clone_from(&shown.stashes);
        }
    }
}

/// Tells the user when the Git panel no longer shows the current state, and takes it back when it
/// does again. Returns whether the status bar changed.
pub(super) fn report_problem(ws: &mut CresoWorkspace, problem: Option<&str>) -> bool {
    let message = problem.map(|reason| tr!("git.refresh.could_not_read_the_repository", reason));
    let Some(news) = failure_news(&mut ws.git.read_failure, message) else {
        return false;
    };
    if let Some(reason) = problem {
        tracing::warn!(reason, "Could not read the state of the Git repository");
    }
    show_failure_news(ws, news);
    true
}

/// Sets the identity of the profile bound to `repo`. Returns why it could not.
pub(in crate::workspace) fn apply_bound_profile(
    repo: &GitRepo,
    profiles: &[GitProfile],
    bindings: &BTreeMap<String, String>,
) -> Result<(), GitError> {
    if profiles.is_empty() {
        return Ok(());
    }
    let root_key = repo.root().to_string_lossy();
    bindings
        .get(root_key.as_ref())
        .and_then(|id| profiles.iter().find(|profile| profile.id == *id))
        .map_or(Ok(()), |profile| {
            repo.set_local_identity(&profile.name, &profile.email)
        })
}

#[cfg(test)]
mod tests;
