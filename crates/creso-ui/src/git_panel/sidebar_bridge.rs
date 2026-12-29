use creso_core::GitSettings;
use creso_kit::{Context, WeakEntity, Window};

use super::GitPanelSection;
use crate::workspace::{CresoWorkspace, commit_message};
use creso_ui_git::git_panel::host::GitPanelAction::{
    AbortOperation, Amend, CancelDiscard, CancelGitRemoteOperation, CheckoutOurs, CheckoutTheirs,
    CommitWithPost, ConfirmGitDiscard, ConfirmGitStashDrop, ContinueMerge, ContinueRebase,
    GenerateCommitMessage, HandleGitEntryClick, MoveGitRepoSection, NavigateGitCommitHistory,
    OpenBranchSwitcherForRepo, OpenCommit, OpenConflict, OpenCreateBranch,
    OpenCreateBranchFromPicker, OpenGitChangesContextMenu, OpenGitFileInEditor, OpenMergePicker,
    RefreshGit, ReorderGitRepoSection, RequestDiscardRow, RevealFolderInExplorer, RunGitRemote,
    ShowSection, StageAll, StagePaths, StashApply, StashPop, StashPush, StashPushOptions,
    ToggleAllowForcePush, ToggleAutoStash, ToggleConfirmSync, ToggleEnableSmartCommit,
    ToggleGitRepoCollapsed, ToggleGitStashesCollapsed, ToggleGitSubmodulesCollapsed,
    ToggleInlineBlame, ToggleRebaseWhenSync, ToggleStageRow, TriggerGitPull, TriggerGitSync,
    UndoLastCommit, UnstageAll,
};
use creso_ui_git::git_panel::host::{GitPanelAction, GitPanelHost};

pub(crate) fn sidebar_host(workspace: WeakEntity<CresoWorkspace>) -> GitPanelHost {
    GitPanelHost::new(move |action, window, cx| {
        workspace
            .update(cx, |ws, cx| dispatch_action(ws, action, window, cx))
            .unwrap_or_default()
    })
}

fn dispatch_action(
    ws: &mut CresoWorkspace,
    action: GitPanelAction<'_>,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) -> bool {
    match action {
        CancelGitRemoteOperation(root) => ws.cancel_git_remote_operation(root, cx),
        ConfirmGitDiscard(root) => ws.confirm_git_discard(root, window, cx),
        ConfirmGitStashDrop(root, entry) => ws.confirm_git_stash_drop(root, entry, window, cx),
        AbortOperation(root) => ws.git_abort_operation_async(root, window, cx),
        Amend(root) => ws.git_amend_async(root, window, cx),
        CheckoutOurs(root, path) => ws.git_checkout_ours_async(root, path, window, cx),
        CheckoutTheirs(root, path) => ws.git_checkout_theirs_async(root, path, window, cx),
        CommitWithPost(root, post) => ws.git_commit_with_post_async(root, post, window, cx),
        ContinueMerge(root) => ws.git_continue_merge_async(root, window, cx),
        ContinueRebase(root) => ws.git_continue_rebase_async(root, window, cx),
        GenerateCommitMessage(root) => commit_message::generate(ws, root, window, cx),
        OpenCommit(root, rev, subject) => ws.git_open_commit_async(root, rev, subject, window, cx),
        OpenConflict(root, path) => {
            crate::workspace::merge_conflicts::open_conflict(ws, &root, &path, window, cx);
        }
        RequestDiscardRow(root, clicked) => ws.git_request_discard_row(root, clicked, cx),
        StageAll(root) => ws.git_stage_all_async(root, window, cx),
        StagePaths(root, paths) => ws.git_stage_paths_async(root, paths, window, cx),
        StashApply(root, index) => ws.git_stash_apply_async(root, index, window, cx),
        StashPop(root) => ws.git_stash_pop_async(root, window, cx),
        StashPush(root) => ws.git_stash_push_async(root, window, cx),
        StashPushOptions(root, options) => {
            ws.git_stash_push_options_async(root, options, window, cx);
        }
        ToggleStageRow(root, clicked) => ws.git_toggle_stage_row_async(root, clicked, window, cx),
        UndoLastCommit(root, allow_if_pushed) => {
            ws.git_undo_last_commit_async(root, allow_if_pushed, window, cx);
        }
        UnstageAll(root) => ws.git_unstage_all_async(root, window, cx),
        HandleGitEntryClick(root, key, event) => {
            ws.handle_git_entry_click(root, key, event, window, cx);
        }
        MoveGitRepoSection(key, delta) => ws.move_git_repo_section(key, delta, cx),
        NavigateGitCommitHistory(root, older) => {
            return ws.navigate_git_commit_history(root, older, window, cx);
        }
        OpenBranchSwitcherForRepo(root) => ws.open_branch_switcher_for_repo(root, window, cx),
        OpenCreateBranch(root, start_point) => {
            ws.open_create_branch(root, start_point, window, cx);
        }
        OpenCreateBranchFromPicker(root) => ws.open_create_branch_from_picker(root, window, cx),
        OpenGitChangesContextMenu(root, key, position) => {
            ws.open_git_changes_context_menu(root, key, position, window, cx);
        }
        OpenGitFileInEditor(root, path) => ws.open_git_file_in_editor(root, path, window, cx),
        OpenMergePicker(root) => ws.open_merge_picker(root, window, cx),
        RefreshGit => {
            let submodules = ws.git.submodules.iter().map(|sub| &sub.repo);
            for repo in ws.git.repo.iter().chain(submodules) {
                repo.forget_refs();
            }
            ws.refresh_git_async(window, cx);
        }
        ReorderGitRepoSection(source_key, target_key) => {
            ws.reorder_git_repo_section(source_key, target_key, cx);
        }
        RevealFolderInExplorer(dir_path) => ws.reveal_folder_in_explorer(dir_path, cx),
        RunGitRemote(root, operation) => ws.run_git_remote_async(root, operation, window, cx),
        ToggleGitRepoCollapsed(root) => {
            ws.toggle_git_repo_collapsed(root, cx);
            cx.notify();
        }
        ToggleGitStashesCollapsed(root) => {
            ws.toggle_git_stashes_collapsed(root, cx);
            cx.notify();
        }
        ToggleGitSubmodulesCollapsed(root) => {
            ws.toggle_git_submodules_collapsed(root, cx);
            cx.notify();
        }
        ToggleInlineBlame => ws.toggle_inline_blame(window, cx),
        TriggerGitPull(root, rebase) => ws.trigger_git_pull(root, rebase, window, cx),
        TriggerGitSync(root, rebase, skip_confirm) => {
            ws.trigger_git_sync(root, rebase, skip_confirm, window, cx);
        }
        ToggleAutoStash => toggle_setting(ws, cx, |git| &mut git.auto_stash),
        ToggleRebaseWhenSync => toggle_setting(ws, cx, |git| &mut git.rebase_when_sync),
        ToggleEnableSmartCommit => toggle_setting(ws, cx, |git| &mut git.enable_smart_commit),
        ToggleConfirmSync => toggle_setting(ws, cx, |git| &mut git.confirm_sync),
        ToggleAllowForcePush => toggle_setting(ws, cx, |git| &mut git.allow_force_push),
        CancelDiscard(root) => {
            ws.set_pending_discard_for_root(root, None);
            cx.notify();
        }
        ShowSection(root, section) => {
            ws.set_git_panel_section_for_root(root, section);
            if section == GitPanelSection::History {
                ws.refresh_git_async(window, cx);
            }
            cx.notify();
        }
    }
    false
}

fn toggle_setting(
    ws: &mut CresoWorkspace,
    cx: &mut Context<'_, CresoWorkspace>,
    field: fn(&mut GitSettings) -> &mut bool,
) {
    let enabled = field(&mut ws.config.git);
    *enabled = !*enabled;
    ws.persist_config_async(cx);
    cx.notify();
}
