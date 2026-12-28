//! What one Git refresh read, and what to say when Git could not answer.

use std::collections::BTreeMap;

use creso_core::GitProfile;
use creso_git::{GitError, GitIdentity, GitRepo, RefsOverview, RepoSummary};

use crate::git_panel::submodules::SubmoduleRefreshSnapshot;
use crate::workspace::CresoWorkspace;
use crate::workspace::git_submodules::collect_submodule_snapshots;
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

/// Whether the last refresh failed, so a repository Git cannot read is reported once and not
/// again with every refresh.
#[derive(Debug, Default)]
pub(crate) struct ReadFailure(bool);

impl ReadFailure {
    /// Takes the result of a refresh. Returns the reason when it is the first failure in a row.
    fn note(&mut self, problem: Option<String>) -> Option<String> {
        let failed_before = std::mem::replace(&mut self.0, problem.is_some());
        problem.filter(|_| !failed_before)
    }
}

/// Tells the user when the Git panel no longer shows the current state. Returns whether it did.
pub(super) fn report_problem(ws: &mut CresoWorkspace, problem: Option<String>) -> bool {
    let Some(reason) = ws.git.read_failure.note(problem) else {
        return false;
    };
    tracing::warn!(%reason, "Could not read the state of the Git repository");
    ws.set_error(tr!("git.refresh.could_not_read_the_repository", reason));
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
mod tests {
    use super::ReadFailure;

    #[test]
    fn a_failure_is_told_once_until_git_answers_again() {
        let mut failure = ReadFailure::default();
        let problem = |text: &str| Some(String::from(text));
        assert_eq!(failure.note(None), None);
        assert_eq!(failure.note(problem("no host")), problem("no host"));
        assert_eq!(failure.note(problem("no host")), None);
        assert_eq!(failure.note(problem("timed out")), None);
        assert_eq!(failure.note(None), None);
        assert_eq!(failure.note(problem("no host")), problem("no host"));
    }
}
