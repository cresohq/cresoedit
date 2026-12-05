//! Mapping of Git status to the Companion's lightweight Git DTOs.

use crate::protocol::{GitFileDto, GitOverviewDto};

/// Converts a `creso_git::RepoSummary` into a serializable lightweight [`GitOverviewDto`].
#[must_use]
pub fn git_overview_from_summary(summary: &creso_git::RepoSummary) -> GitOverviewDto {
    let map_entries = |entries: &[creso_git::StatusEntry]| -> Vec<GitFileDto> {
        entries
            .iter()
            .map(|entry| GitFileDto {
                path: entry.path.clone(),
                original_path: entry.original_path.clone(),
                badge: entry.kind.badge().to_owned(),
                is_submodule: entry.is_submodule,
            })
            .collect()
    };

    GitOverviewDto {
        is_repo: true,
        branch: summary.branch.clone(),
        detached: summary.detached,
        upstream: summary.upstream.clone(),
        ahead: summary.ahead,
        behind: summary.behind,
        in_merge: summary.in_merge,
        in_rebase: summary.in_rebase,
        staged: map_entries(&summary.staged),
        unstaged: map_entries(&summary.unstaged),
        untracked: map_entries(&summary.untracked),
        conflicted: map_entries(&summary.conflicted),
    }
}

/// Computes total dirty entry count for a [`GitOverviewDto`].
#[must_use]
pub const fn git_dirty_count(git: &GitOverviewDto) -> usize {
    git.staged.len() + git.unstaged.len() + git.untracked.len() + git.conflicted.len()
}
