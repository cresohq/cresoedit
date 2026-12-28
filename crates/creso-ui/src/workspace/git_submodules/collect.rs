//! Reads the state of every submodule for a Git refresh.

use std::collections::BTreeMap;

use creso_core::GitProfile;
use creso_git::{GitRepo, RefsOverview, RepoSummary};

use crate::git_panel::submodules::{
    SubmoduleRefreshSnapshot, collect_submodule_paths_from_summary,
};
use crate::workspace::git_ops::apply_bound_profile;

/// Discovers initialized submodules under `root_repo` on a background thread and collects their
/// status, branches, identity, history, and stashes. Also returns the first reason why something
/// could not be read; a submodule without a readable status is left out.
pub(in crate::workspace) fn collect_submodule_snapshots(
    root_repo: &GitRepo,
    root_summary: Option<&RepoSummary>,
    profiles: &[GitProfile],
    bindings: &BTreeMap<String, String>,
    known: &[GitRepo],
) -> (Vec<SubmoduleRefreshSnapshot>, Option<String>) {
    let extra_paths = root_summary.map_or_default(collect_submodule_paths_from_summary);
    let discovered = root_repo.discover_submodules(&extra_paths);

    let mut problem = None;
    let mut snapshots = Vec::with_capacity(discovered.len());
    for (info, found) in discovered {
        // The handle of the last refresh still knows its refs.
        let sub_repo = known
            .iter()
            .find(|repo| repo.root() == found.root())
            .cloned()
            .unwrap_or(found);
        let mut note = |reason: String| {
            problem.get_or_insert_with(|| format!("{}: {reason}", info.rel_path));
        };
        if let Err(err) = apply_bound_profile(&sub_repo, profiles, bindings) {
            note(err.to_string());
        }

        let summary = match sub_repo.status() {
            Ok(summary) => summary,
            Err(err) => {
                note(err.to_string());
                continue;
            }
        };
        let RefsOverview {
            branches,
            history,
            stashes,
            problem: refs_problem,
        } = sub_repo.refs_overview();
        if let Some(reason) = refs_problem {
            note(reason);
        }
        let identity = sub_repo.identity().ok();

        snapshots.push(SubmoduleRefreshSnapshot {
            rel_path: info.rel_path,
            repo: sub_repo,
            summary,
            branches,
            identity,
            history,
            stashes,
        });
    }

    (snapshots, problem)
}
