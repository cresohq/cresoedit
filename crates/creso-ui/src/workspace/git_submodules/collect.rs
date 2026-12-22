//! Reads the state of every submodule for a Git refresh.

use std::collections::BTreeMap;

use creso_core::GitProfile;
use creso_git::{GitRepo, RefsOverview, RepoSummary};

use crate::git_panel::submodules::{
    SubmoduleRefreshSnapshot, collect_submodule_paths_from_summary,
};

/// Discovers initialized submodules under `root_repo` on a background thread and collects their
/// status, branches, identity, history, and stashes.
pub(in crate::workspace) fn collect_submodule_snapshots(
    root_repo: &GitRepo,
    root_summary: Option<&RepoSummary>,
    profiles: &[GitProfile],
    bindings: &BTreeMap<String, String>,
    known: &[GitRepo],
) -> Vec<SubmoduleRefreshSnapshot> {
    let extra_paths = root_summary.map_or_default(collect_submodule_paths_from_summary);
    let discovered = root_repo.discover_submodules(&extra_paths);

    let mut snapshots = Vec::with_capacity(discovered.len());
    for (info, found) in discovered {
        // The handle of the last refresh still knows its refs.
        let sub_repo = known
            .iter()
            .find(|repo| repo.root() == found.root())
            .cloned()
            .unwrap_or(found);
        if !profiles.is_empty() {
            let root_key = sub_repo.root().to_string_lossy().to_string();
            if let Some(profile) = bindings
                .get(&root_key)
                .and_then(|id| profiles.iter().find(|p| p.id == *id))
            {
                let _ = sub_repo.set_local_identity(&profile.name, &profile.email);
            }
        }

        let summary = sub_repo.status();
        let Ok(summary) = summary else {
            continue;
        };
        let RefsOverview {
            branches,
            history,
            stashes,
        } = sub_repo.refs_overview();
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

    snapshots
}
