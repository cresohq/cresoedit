use crate::git_panel::host::GitPanelAction;
use crate::git_panel::host::GitPanelHost;
use std::fmt::Write as _;
use std::path::PathBuf;

use super::GitOperationStatus;
use super::model::GitRepoModel;
use super::view::GitPanelCx;
use creso_core::{GitSettings, PostCommitCommand};
use creso_git::RepoSummary;
use creso_kit::component::{
    Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    input::{MoveDown, MoveUp, Textarea},
    menu::{DropdownMenu, PopupMenuItem},
};
use creso_kit::{Div, InteractiveElement, IntoElement, ParentElement, Styled, div, px};

/// Shared width for the compact auxiliary buttons (`✦` AI and `▾`) aligned right of Commit.
///
/// Wide enough that the AI loading spinner is not clipped (spinner + padding ≈ 14–16px).
const COMMIT_SIDE_BUTTON_WIDTH: f32 = 40.0;

/// Larger caret for the commit-actions dropdown (default small-button `text_sm` makes `▾` too faint).
fn commit_menu_caret() -> Div {
    div().text_base().child("▾")
}

/// Context-sensitive primary action shown in the Git commit box (Cursor / VS Code `ActionButton`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum PrimaryGitAction {
    /// Continue an in-progress rebase once conflicts are resolved.
    ContinueRebase,
    /// Finish an in-progress merge once conflicts are resolved.
    ContinueMerge,
    /// Commit changes (with optional post-commit Push / Sync).
    Commit(PostCommitCommand),
    /// Publish a local branch that has no upstream yet.
    PublishBranch,
    /// Synchronize incoming/outgoing commits with upstream.
    SyncChanges,
}

/// View model for the primary Git sidebar button.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PrimaryGitActionModel {
    pub(super) label: String,
    pub(super) tooltip: String,
    pub(super) action: PrimaryGitAction,
    pub(super) disabled: bool,
}

/// Returns whether the repository has changes ready to commit, matching Cursor / VS Code's
/// `repositoryHasChangesToCommit()` (dirty submodules alone do not hide Publish / Sync).
fn has_committable_changes(summary: &RepoSummary, git_cfg: &GitSettings) -> bool {
    if !summary.staged.is_empty() {
        return true;
    }
    if git_cfg.enable_smart_commit || git_cfg.suggest_smart_commit {
        let has_unstaged_files = summary.unstaged.iter().any(|entry| !entry.is_submodule);
        return has_unstaged_files || !summary.untracked.is_empty();
    }
    false
}

/// Resolves the primary sidebar button label & action using Cursor / VS Code priority rules:
///
/// 1. In rebase (no unresolved conflicts) → `Continue Rebase`
/// 2. In merge (no unresolved conflicts) → `Continue Merge`
/// 3. Has local changes to commit → `Commit` (or configured post-commit variant)
/// 4. Clean tree without upstream → `Publish Branch`
/// 5. Clean tree with incoming/outgoing commits → `Sync Changes {behind}↓ {ahead}↑`
/// 6. Otherwise → `Commit`
#[must_use]
pub(super) fn primary_action_model(
    summary: &RepoSummary,
    git_cfg: &GitSettings,
    busy: bool,
) -> PrimaryGitActionModel {
    let has_conflicts = !summary.conflicted.is_empty();
    let post_commit = git_cfg.post_commit_command;

    if summary.in_rebase {
        return PrimaryGitActionModel {
            label: String::from(tr!("git.commit.continue_rebase")),
            tooltip: String::from(tr!("git.commit.continue_in_progress_rebase")),
            action: PrimaryGitAction::ContinueRebase,
            disabled: busy || has_conflicts,
        };
    }

    if summary.in_merge {
        return PrimaryGitActionModel {
            label: String::from(tr!("git.commit.continue_merge")),
            tooltip: String::from(tr!("git.commit.commit_resolved_merge")),
            action: PrimaryGitAction::ContinueMerge,
            disabled: busy || has_conflicts,
        };
    }

    if has_committable_changes(summary, git_cfg) {
        return PrimaryGitActionModel {
            label: creso_i18n::library_text(post_commit.label()).to_owned(),
            tooltip: String::from(tr!("git.commit.commit_changes_stages_all_via_smart")),
            action: PrimaryGitAction::Commit(post_commit),
            disabled: busy,
        };
    }

    if !summary.detached && summary.upstream.is_none() {
        return PrimaryGitActionModel {
            label: String::from(tr!("git.shared.publish_branch")),
            tooltip: tr!(
                "git.commit.publish_branch_to_remote",
                branch = summary.branch
            ),
            action: PrimaryGitAction::PublishBranch,
            disabled: busy,
        };
    }

    if !summary.detached
        && let Some(upstream) = summary.upstream.as_deref()
        && (summary.ahead > 0 || summary.behind > 0)
    {
        let mut label = String::from(tr!("git.commit.sync_changes"));
        if summary.behind > 0 {
            let _ = write!(label, " {}↓", summary.behind);
        }
        if summary.ahead > 0 {
            let _ = write!(label, " {}↑", summary.ahead);
        }
        return PrimaryGitActionModel {
            label,
            tooltip: super::status_sync::sync_tooltip(upstream, summary.behind, summary.ahead),
            action: PrimaryGitAction::SyncChanges,
            disabled: busy,
        };
    }

    PrimaryGitActionModel {
        label: creso_i18n::library_text(post_commit.label()).to_owned(),
        tooltip: String::from(tr!("git.commit.commit_changes")),
        action: PrimaryGitAction::Commit(post_commit),
        disabled: busy,
    }
}

impl GitPanelCx<'_> {
    pub(super) fn render_git_commit_box(&self, view: &GitRepoModel) -> Div {
        let workspace = self.host();
        let summary = &*view.summary;
        let slot = view.ui_slot;
        let repo_root = view.root();
        let ai_root = repo_root.clone();
        let older_root = repo_root.clone();
        let newer_root = repo_root.clone();
        let remote_running = view
            .operation_status
            .as_ref()
            .is_some_and(GitOperationStatus::is_busy);
        let (can_amend, can_undo) = commit_action_availability(summary, remote_running);
        let can_publish = !summary.detached && summary.upstream.is_none();
        let primary = primary_action_model(summary, &self.model.git_settings, remote_running);
        let ai_busy = self.model.ai_commit_gen.is_busy();
        let ai_loading_here = self.model.ai_loading_for(&repo_root);

        let flags = CommitActionFlags {
            remote_running,
            can_amend,
            can_undo,
            can_publish,
        };

        div()
            .flex()
            .flex_col()
            .gap_1p5()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .capture_action(self.listener(move |this, _: &MoveUp, window, cx| {
                                if this.try_dispatch(
                                    GitPanelAction::NavigateGitCommitHistory(&older_root, true),
                                    window,
                                    cx,
                                ) {
                                    cx.stop_propagation();
                                }
                            }))
                            .capture_action(self.listener(move |this, _: &MoveDown, window, cx| {
                                if this.try_dispatch(
                                    GitPanelAction::NavigateGitCommitHistory(&newer_root, false),
                                    window,
                                    cx,
                                ) {
                                    cx.stop_propagation();
                                }
                            }))
                            .child(
                                Textarea::new(&view.commit_input)
                                    .small()
                                    .aria_label(tr!("git.commit.commit_message_use_up_and_down")),
                            ),
                    )
                    .child({
                        // While loading, omit the `✦` label so only the spinner is shown —
                        // otherwise spinner + label overflow the fixed width and clip on the left.
                        let ai_button = Button::new(("git-ai-commit", slot))
                            .small()
                            .compact()
                            .w(px(COMMIT_SIDE_BUTTON_WIDTH))
                            .flex_shrink_0()
                            .secondary()
                            .tooltip(tr!("git.commit.generate_commit_message_with_the"))
                            .loading(ai_loading_here)
                            .disabled(ai_busy)
                            .on_click(move |_, window, cx| {
                                workspace.dispatch(
                                    GitPanelAction::GenerateCommitMessage(ai_root.clone()),
                                    window,
                                    cx,
                                );
                            });
                        if ai_loading_here {
                            ai_button
                        } else {
                            ai_button.label("✦")
                        }
                    }),
            )
            .child(self.render_commit_actions(slot, repo_root, primary, flags))
    }

    fn render_commit_actions(
        &self,
        slot: usize,
        repo_root: PathBuf,
        primary: PrimaryGitActionModel,
        flags: CommitActionFlags,
    ) -> Div {
        let action = primary.action;
        let root_submit = repo_root.clone();

        div()
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .child(
                div().flex_1().min_w(px(0.0)).child(
                    Button::new(("git-commit-submit", slot))
                        .small()
                        .primary()
                        .w_full()
                        .loading(flags.remote_running)
                        .disabled(primary.disabled)
                        .label(primary.label)
                        .tooltip(primary.tooltip)
                        .on_click(self.listener(move |this, _, window, cx| match action {
                            PrimaryGitAction::ContinueRebase => {
                                this.dispatch(
                                    GitPanelAction::ContinueRebase(root_submit.clone()),
                                    window,
                                    cx,
                                );
                            }
                            PrimaryGitAction::ContinueMerge => {
                                this.dispatch(
                                    GitPanelAction::ContinueMerge(root_submit.clone()),
                                    window,
                                    cx,
                                );
                            }
                            PrimaryGitAction::Commit(post) => {
                                this.dispatch(
                                    GitPanelAction::CommitWithPost(root_submit.clone(), post),
                                    window,
                                    cx,
                                );
                            }
                            PrimaryGitAction::PublishBranch => {
                                this.dispatch(
                                    GitPanelAction::RunGitRemote(
                                        root_submit.clone(),
                                        super::GitRemoteOperation::Publish,
                                    ),
                                    window,
                                    cx,
                                );
                            }
                            PrimaryGitAction::SyncChanges => {
                                this.dispatch(
                                    GitPanelAction::TriggerGitSync(
                                        root_submit.clone(),
                                        None,
                                        false,
                                    ),
                                    window,
                                    cx,
                                );
                            }
                        })),
                ),
            )
            .child(self.render_commit_dropdown(slot, repo_root, flags))
    }

    fn render_commit_dropdown(
        &self,
        slot: usize,
        repo_root: PathBuf,
        flags: CommitActionFlags,
    ) -> impl IntoElement {
        let workspace = self.host();
        Button::new(("git-commit-actions-menu", slot))
            .small()
            .compact()
            .w(px(COMMIT_SIDE_BUTTON_WIDTH))
            .flex_shrink_0()
            .secondary()
            .accessibility_label(tr!("git.commit.commit_actions"))
            .tooltip(tr!("git.commit.commit_actions"))
            .disabled(flags.remote_running)
            .child(commit_menu_caret())
            .dropdown_menu(move |menu, _, _| {
                let mut menu = append_commit_post_items(menu, &workspace, &repo_root);
                if flags.can_publish {
                    let ws = workspace.clone();
                    let root = repo_root.clone();
                    menu = menu.separator().item(
                        PopupMenuItem::new(tr!("git.shared.publish_branch")).on_click(
                            move |_, window, cx| {
                                ws.dispatch(
                                    GitPanelAction::RunGitRemote(
                                        root.clone(),
                                        super::GitRemoteOperation::Publish,
                                    ),
                                    window,
                                    cx,
                                );
                            },
                        ),
                    );
                }
                append_commit_amend_undo_items(menu, &workspace, &repo_root, flags)
            })
    }
}

fn append_commit_post_items(
    menu: creso_kit::component::menu::PopupMenu,
    workspace: &GitPanelHost,
    repo_root: &std::path::Path,
) -> creso_kit::component::menu::PopupMenu {
    let item = |label: &'static str, post: PostCommitCommand| {
        let ws = workspace.clone();
        let root = repo_root.to_path_buf();
        PopupMenuItem::new(label).on_click(move |_, window, cx| {
            ws.dispatch(
                GitPanelAction::CommitWithPost(root.clone(), post),
                window,
                cx,
            );
        })
    };
    menu.item(item(tr!("git.shared.commit"), PostCommitCommand::None))
        .item(item(tr!("git.commit.commit_push"), PostCommitCommand::Push))
        .item(item(tr!("git.commit.commit_sync"), PostCommitCommand::Sync))
}

fn append_commit_amend_undo_items(
    menu: creso_kit::component::menu::PopupMenu,
    workspace: &GitPanelHost,
    repo_root: &std::path::Path,
    flags: CommitActionFlags,
) -> creso_kit::component::menu::PopupMenu {
    let ws_amend = workspace.clone();
    let root_amend = repo_root.to_path_buf();
    let ws_undo = workspace.clone();
    let root_undo = repo_root.to_path_buf();
    menu.separator()
        .item(
            PopupMenuItem::new(tr!("git.shared.commit_amend"))
                .disabled(!flags.can_amend)
                .on_click(move |_, window, cx| {
                    ws_amend.dispatch(GitPanelAction::Amend(root_amend.clone()), window, cx);
                }),
        )
        .item(
            PopupMenuItem::new(tr!("git.shared.undo_last_commit"))
                .disabled(!flags.can_undo)
                .on_click(move |_, window, cx| {
                    ws_undo.dispatch(
                        GitPanelAction::UndoLastCommit(root_undo.clone(), false),
                        window,
                        cx,
                    );
                }),
        )
}

#[derive(Clone, Copy)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "Compact enablement flags shared by commit button and dropdown menu"
)]
struct CommitActionFlags {
    remote_running: bool,
    can_amend: bool,
    can_undo: bool,
    can_publish: bool,
}

/// Whether "Commit (Amend)" and "Undo Last Commit" are enabled in the commit button dropdown.
const fn commit_action_availability(summary: &RepoSummary, remote_running: bool) -> (bool, bool) {
    let can_amend = !(summary.detached
        || summary.in_merge
        || summary.in_rebase
        || summary.unborn
        || summary.head_is_pushed());
    (can_amend, can_undo_last_commit(summary, remote_running))
}

/// Whether "Undo Last Commit" is enabled. A pushed tip commit can be undone too (after a
/// confirmation), so only a missing commit, a detached `HEAD`, a merge or rebase in progress, or
/// a running Git operation disable it.
pub(super) const fn can_undo_last_commit(summary: &RepoSummary, busy: bool) -> bool {
    !(busy || summary.unborn || summary.detached || summary.in_merge || summary.in_rebase)
}

#[cfg(test)]
mod tests;
