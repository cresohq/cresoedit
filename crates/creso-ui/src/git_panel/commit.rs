use std::fmt::Write as _;

use super::GitOperationStatus;
use crate::workspace::CresoWorkspace;
use creso_core::{GitSettings, PostCommitCommand};
use creso_git::RepoSummary;
use gpui_kit::component::{
    Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    input::Input,
    menu::{DropdownMenu, PopupMenuItem},
};
use gpui_kit::{Context, Div, IntoElement, ParentElement, Styled, div, px};

/// Shared width for the compact auxiliary buttons (`✦` AI and `▾`) aligned right of Commit.
const COMMIT_SIDE_BUTTON_WIDTH: f32 = 32.0;

/// Context-sensitive primary action shown in the Git commit box (Cursor / VS Code `ActionButton`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PrimaryGitAction {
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
pub(crate) struct PrimaryGitActionModel {
    pub(crate) label: String,
    pub(crate) tooltip: String,
    pub(crate) action: PrimaryGitAction,
    pub(crate) disabled: bool,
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
pub(crate) fn primary_action_model(
    summary: &RepoSummary,
    git_cfg: &GitSettings,
    busy: bool,
) -> PrimaryGitActionModel {
    let has_conflicts = !summary.conflicted.is_empty();
    let post_commit = git_cfg.post_commit_command;

    if summary.in_rebase {
        return PrimaryGitActionModel {
            label: String::from("Continue Rebase"),
            tooltip: String::from("Continue in-progress rebase"),
            action: PrimaryGitAction::ContinueRebase,
            disabled: busy || has_conflicts,
        };
    }

    if summary.in_merge {
        return PrimaryGitActionModel {
            label: String::from("Continue Merge"),
            tooltip: String::from("Commit resolved merge"),
            action: PrimaryGitAction::ContinueMerge,
            disabled: busy || has_conflicts,
        };
    }

    if has_committable_changes(summary, git_cfg) {
        return PrimaryGitActionModel {
            label: post_commit.label().to_owned(),
            tooltip: String::from("Commit changes (stages all via Smart Commit if nothing staged)"),
            action: PrimaryGitAction::Commit(post_commit),
            disabled: busy,
        };
    }

    if !summary.detached && summary.upstream.is_none() {
        return PrimaryGitActionModel {
            label: String::from("Publish Branch"),
            tooltip: format!("Publish Branch “{}” to remote", summary.branch),
            action: PrimaryGitAction::PublishBranch,
            disabled: busy,
        };
    }

    if !summary.detached
        && let Some(upstream) = summary.upstream.as_deref()
        && (summary.ahead > 0 || summary.behind > 0)
    {
        let mut label = String::from("Sync Changes");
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
        label: post_commit.label().to_owned(),
        tooltip: String::from("Commit changes"),
        action: PrimaryGitAction::Commit(post_commit),
        disabled: busy,
    }
}

impl CresoWorkspace {
    pub(super) fn render_git_commit_box(
        &self,
        summary: &RepoSummary,
        cx: &Context<'_, Self>,
    ) -> Div {
        let workspace = cx.weak_entity();
        let remote_running = matches!(
            self.git_operation_status,
            Some(GitOperationStatus::Running(_))
        );
        let (can_amend, can_undo) = commit_action_availability(summary, remote_running);
        let can_publish = !summary.detached && summary.upstream.is_none();
        let primary = primary_action_model(summary, &self.config.git, remote_running);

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
                            .child(Input::new(&self.git_commit_input).small()),
                    )
                    .child(
                        Button::new("git-ai-commit")
                            .small()
                            .compact()
                            .w(px(COMMIT_SIDE_BUTTON_WIDTH))
                            .flex_shrink_0()
                            .secondary()
                            .label("✦")
                            .tooltip("Generate commit message with the configured agent")
                            .loading(self.ai_commit_gen.is_busy())
                            .disabled(self.ai_commit_gen.is_busy())
                            .on_click(move |_, window, cx| {
                                let _ = workspace.update(cx, |this, cx| {
                                    this.git_generate_commit_message_async(window, cx);
                                });
                            }),
                    ),
            )
            .child(Self::render_commit_actions(primary, flags, cx))
    }

    fn render_commit_actions(
        primary: PrimaryGitActionModel,
        flags: CommitActionFlags,
        cx: &Context<'_, Self>,
    ) -> Div {
        let action = primary.action;

        div()
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .child(
                div().flex_1().min_w(px(0.0)).child(
                    Button::new("git-commit-submit")
                        .small()
                        .primary()
                        .w_full()
                        .loading(flags.remote_running)
                        .disabled(primary.disabled)
                        .label(primary.label)
                        .tooltip(primary.tooltip)
                        .on_click(cx.listener(move |this, _, window, cx| match action {
                            PrimaryGitAction::ContinueRebase => {
                                this.git_continue_rebase_async(window, cx);
                            }
                            PrimaryGitAction::ContinueMerge => {
                                this.git_continue_merge_async(window, cx);
                            }
                            PrimaryGitAction::Commit(post) => {
                                this.git_commit_with_post_async(post, window, cx);
                            }
                            PrimaryGitAction::PublishBranch => {
                                this.run_git_remote_async(
                                    super::GitRemoteOperation::Publish,
                                    window,
                                    cx,
                                );
                            }
                            PrimaryGitAction::SyncChanges => {
                                this.trigger_git_sync(None, false, window, cx);
                            }
                        })),
                ),
            )
            .child(Self::render_commit_dropdown(flags, cx))
    }

    fn render_commit_dropdown(
        flags: CommitActionFlags,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let workspace = cx.weak_entity();
        Button::new("git-commit-actions-menu")
            .small()
            .compact()
            .w(px(COMMIT_SIDE_BUTTON_WIDTH))
            .flex_shrink_0()
            .secondary()
            .label("▾")
            .tooltip("Commit Actions")
            .disabled(flags.remote_running)
            .dropdown_menu(move |menu, _, _| {
                let mut menu = menu
                    .item(PopupMenuItem::new("Commit").on_click({
                        let ws = workspace.clone();
                        move |_, window, cx| {
                            let _ = ws.update(cx, |this, cx| {
                                this.git_commit_with_post_async(
                                    PostCommitCommand::None,
                                    window,
                                    cx,
                                );
                            });
                        }
                    }))
                    .item(PopupMenuItem::new("Commit & Push").on_click({
                        let ws = workspace.clone();
                        move |_, window, cx| {
                            let _ = ws.update(cx, |this, cx| {
                                this.git_commit_with_post_async(
                                    PostCommitCommand::Push,
                                    window,
                                    cx,
                                );
                            });
                        }
                    }))
                    .item(PopupMenuItem::new("Commit & Sync").on_click({
                        let ws = workspace.clone();
                        move |_, window, cx| {
                            let _ = ws.update(cx, |this, cx| {
                                this.git_commit_with_post_async(
                                    PostCommitCommand::Sync,
                                    window,
                                    cx,
                                );
                            });
                        }
                    }));

                if flags.can_publish {
                    menu = menu
                        .separator()
                        .item(PopupMenuItem::new("Publish Branch").on_click({
                            let ws = workspace.clone();
                            move |_, window, cx| {
                                let _ = ws.update(cx, |this, cx| {
                                    this.run_git_remote_async(
                                        super::GitRemoteOperation::Publish,
                                        window,
                                        cx,
                                    );
                                });
                            }
                        }));
                }

                menu.separator()
                    .item(
                        PopupMenuItem::new("Commit (Amend)")
                            .disabled(!flags.can_amend)
                            .on_click({
                                let ws = workspace.clone();
                                move |_, window, cx| {
                                    let _ = ws.update(cx, |this, cx| {
                                        this.git_amend_async(window, cx);
                                    });
                                }
                            }),
                    )
                    .item(
                        PopupMenuItem::new("Undo Last Commit")
                            .disabled(!flags.can_undo)
                            .on_click({
                                let ws = workspace.clone();
                                move |_, window, cx| {
                                    let _ = ws.update(cx, |this, cx| {
                                        this.git_undo_last_commit_async(false, window, cx);
                                    });
                                }
                            }),
                    )
            })
    }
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

const fn commit_action_availability(summary: &RepoSummary, remote_running: bool) -> (bool, bool) {
    let can_amend = !(summary.detached
        || summary.in_merge
        || summary.in_rebase
        || (summary.upstream.is_some() && summary.ahead == 0));
    (can_amend, can_amend && !remote_running)
}

#[cfg(test)]
mod tests {
    use creso_core::{GitSettings, PostCommitCommand};
    use creso_git::{FileChangeKind, RepoSummary, StatusEntry};

    use super::{PrimaryGitAction, commit_action_availability, primary_action_model};

    fn empty_summary() -> RepoSummary {
        RepoSummary {
            repo_root: std::path::PathBuf::new(),
            branch: String::from("main"),
            detached: false,
            upstream: None,
            ahead: 0,
            behind: 0,
            staged: Vec::new(),
            unstaged: Vec::new(),
            untracked: Vec::new(),
            conflicted: Vec::new(),
            in_merge: false,
            in_rebase: false,
        }
    }

    #[test]
    fn permits_amend_and_undo_for_local_commits() {
        let summary = empty_summary();
        assert_eq!(commit_action_availability(&summary, false), (true, true));
        assert_eq!(commit_action_availability(&summary, true), (true, false));
        let ahead = RepoSummary {
            upstream: Some(String::from("origin/main")),
            ahead: 1,
            ..summary
        };
        assert_eq!(commit_action_availability(&ahead, false), (true, true));
    }

    #[test]
    fn disables_amend_and_undo_during_special_states_or_at_upstream() {
        for summary in [
            RepoSummary {
                detached: true,
                ..empty_summary()
            },
            RepoSummary {
                in_merge: true,
                ..empty_summary()
            },
            RepoSummary {
                in_rebase: true,
                ..empty_summary()
            },
            RepoSummary {
                upstream: Some(String::from("origin/main")),
                ..empty_summary()
            },
        ] {
            assert_eq!(commit_action_availability(&summary, false), (false, false));
        }
    }

    #[test]
    fn primary_action_switches_between_commit_publish_sync_and_continue() {
        let cfg = GitSettings::default();

        // Clean without upstream -> Publish Branch.
        let unpublished = empty_summary();
        let model = primary_action_model(&unpublished, &cfg, false);
        assert_eq!(model.action, PrimaryGitAction::PublishBranch);
        assert_eq!(model.label, "Publish Branch");

        // Dirty submodule alone must not block Publish Branch (Cursor / VS Code parity).
        let dirty_submodule = RepoSummary {
            unstaged: vec![StatusEntry {
                path: String::from("vendor/sub"),
                original_path: None,
                kind: FileChangeKind::Modified,
                is_submodule: true,
            }],
            ..empty_summary()
        };
        let model = primary_action_model(&dirty_submodule, &cfg, false);
        assert_eq!(model.action, PrimaryGitAction::PublishBranch);

        // Clean with upstream + ahead/behind -> Sync Changes.
        let diverged = RepoSummary {
            upstream: Some(String::from("origin/main")),
            behind: 1,
            ahead: 2,
            ..empty_summary()
        };
        let model = primary_action_model(&diverged, &cfg, false);
        assert_eq!(model.action, PrimaryGitAction::SyncChanges);
        assert_eq!(model.label, "Sync Changes 1↓ 2↑");

        // Local file changes present -> Commit takes priority over Sync/Publish.
        let dirty = RepoSummary {
            unstaged: vec![StatusEntry {
                path: String::from("src/lib.rs"),
                original_path: None,
                kind: FileChangeKind::Modified,
                is_submodule: false,
            }],
            ..diverged
        };
        let sync_cfg = GitSettings {
            post_commit_command: PostCommitCommand::Sync,
            ..cfg
        };
        let model = primary_action_model(&dirty, &sync_cfg, false);
        assert_eq!(
            model.action,
            PrimaryGitAction::Commit(PostCommitCommand::Sync)
        );
        assert_eq!(model.label, "Commit & Sync");

        // Rebase in progress -> Continue Rebase.
        let rebasing = RepoSummary {
            in_rebase: true,
            ..empty_summary()
        };
        let model = primary_action_model(&rebasing, &cfg, false);
        assert_eq!(model.action, PrimaryGitAction::ContinueRebase);
        assert!(!model.disabled);
    }
}
