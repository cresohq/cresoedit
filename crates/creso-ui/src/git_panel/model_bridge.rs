use creso_core::ROOT_REPO_KEY;

use super::GitOperationStatus;
use super::model::{ActiveDiffKey, GitPanelModel, GitRepoModel, root_repo_title};
use super::submodules::submodule_has_panel_activity;
use crate::workspace::CresoWorkspace;
use crate::workspace::git_pending_commit::panel_status;

pub(crate) fn git_panel_model(ws: &CresoWorkspace) -> GitPanelModel {
    let git = &ws.git;
    GitPanelModel {
        repos: repos_from_workspace(ws),
        submodule_paths: git
            .submodules
            .iter()
            .map(|sub| sub.rel_path.clone())
            .collect(),
        has_project: ws.explorer.tree.is_some(),
        untrusted: git.untrusted.clone(),
        git_settings: ws.config.git.clone(),
        file_display: ws.config.file_display,
        icons: ws.file_icons(),
        worktree_active: git.worktree.root.is_some(),
        ai_commit_gen: git.ai_commit_gen,
        ai_commit_gen_repo: git.ai_commit_gen_repo.clone(),
        active_diff: git.active_diff.as_ref().map(ActiveDiffKey::from_view),
        focus_handle: ws.explorer.focus_handle.clone(),
    }
}

fn repos_from_workspace(ws: &CresoWorkspace) -> Vec<GitRepoModel> {
    let git = &ws.git;
    let (Some(root_repo), Some(root_summary)) = (&git.repo, &git.summary) else {
        return Vec::new();
    };
    let mut repos = Vec::with_capacity(git.submodules.len().saturating_add(1));
    repos.push(GitRepoModel {
        root: root_repo.root().to_path_buf(),
        summary: root_summary.clone(),
        history: git.history.clone(),
        stashes: git.stashes.clone(),
        section: git.section,
        collapse: git.collapse,
        commit_input: git.commit_input.clone(),
        operation_status: panel_status(
            git.operation_status.as_ref(),
            ws.git_commit_pending(root_repo.root()),
        ),
        selected: git.selected.clone(),
        pending_discard: git.pending_discard.clone(),
        repo_key: ROOT_REPO_KEY.to_owned(),
        title: root_repo_title(root_repo.root()),
        is_submodule: false,
        ui_slot: 0,
        shown_without_draft: true,
    });
    for (idx, sub) in git.submodules.iter().enumerate() {
        let operation_status = panel_status(
            sub.operation_status.as_ref(),
            ws.git_commit_pending(sub.repo.root()),
        );
        let operation_notice = operation_status
            .as_ref()
            .and_then(GitOperationStatus::panel_notice)
            .is_some();
        repos.push(GitRepoModel {
            root: sub.repo.root().to_path_buf(),
            summary: sub.summary.clone(),
            history: sub.history.clone(),
            stashes: sub.stashes.clone(),
            section: sub.section,
            collapse: sub.collapse,
            commit_input: sub.commit_input.clone(),
            operation_status,
            selected: sub.selected.clone(),
            pending_discard: sub.pending_discard.clone(),
            repo_key: sub.rel_path.clone(),
            title: sub.rel_path.clone(),
            is_submodule: true,
            ui_slot: idx.saturating_add(1),
            shown_without_draft: submodule_has_panel_activity(
                &sub.summary,
                !sub.stashes.is_empty(),
                operation_notice,
                false,
            ),
        });
    }
    // A stable sort, so hiding sections afterwards keeps the saved order.
    if let Some(saved) = ws.saved_workspace_git_panel_state() {
        saved.sort_by_order(&mut repos, |repo| repo.repo_key.as_str());
    }
    repos
}
