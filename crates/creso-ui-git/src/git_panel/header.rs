use crate::git_panel::host::GitPanelAction;
use crate::git_panel::host::GitPanelHost;
use std::path::{Path, PathBuf};

use super::force_push::force_push_item;
use super::model::GitRepoModel;
use super::view::{GitPanelCx, small_button};
use super::{GitOperationStatus, GitRemoteOperation};
use creso_core::GitSettings;
use creso_git::{ForcePushMode, RepoSummary, StashOptions};
use creso_kit::component::{
    ActiveTheme, Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    menu::{DropdownMenu, PopupMenu, PopupMenuItem},
};
use creso_kit::{
    App, ClickEvent, Div, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder as _, px,
};

impl GitPanelCx<'_> {
    pub(super) fn render_git_operation_banner(&self, view: &GitRepoModel, cx: &App) -> Option<Div> {
        let summary = &*view.summary;
        if !summary.in_merge && !summary.in_rebase {
            return None;
        }
        let theme = cx.theme();
        let danger = theme.danger;
        let label = if summary.in_rebase {
            tr!("git.header.rebase_in_progress")
        } else {
            tr!("git.header.merge_in_progress")
        };
        let mut row = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .p_2()
            .rounded_md()
            .border_1()
            .border_color(danger)
            .child(div().text_xs().text_color(danger).child(label));
        if summary.in_rebase && summary.conflicted.is_empty() {
            let button = small_button(
                ("git-continue-rebase", view.ui_slot),
                tr!("common.continue"),
                theme.secondary_foreground,
            );
            row = row.child(
                button
                    .bg(theme.secondary)
                    .on_click(self.on_repo(view, GitPanelAction::ContinueRebase)),
            );
        }
        let button = small_button(
            ("git-abort-operation", view.ui_slot),
            tr!("git.header.abort"),
            theme.danger_foreground,
        );
        row = row.child(
            button
                .bg(danger)
                .on_click(self.on_repo(view, GitPanelAction::AbortOperation)),
        );
        Some(row)
    }

    pub(super) fn render_git_header(&self, view: &GitRepoModel, cx: &App) -> Div {
        let theme = cx.theme();
        let heading_color = theme.foreground;
        let button_surface = theme.secondary;
        let button_hover = theme.secondary_hover;
        let summary = &*view.summary;
        let slot = view.ui_slot;
        let root_branch = view.root();
        let root_sync = view.root();
        let syncing = view
            .operation_status
            .as_ref()
            .is_some_and(GitOperationStatus::is_remote_running);
        let busy = view
            .operation_status
            .as_ref()
            .is_some_and(GitOperationStatus::is_busy);
        let header_sync = super::status_sync::status_bar_sync_model(summary, syncing, busy);

        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_1()
                    .child(
                        div()
                            .id(("git-branch-header-btn", slot))
                            .flex()
                            .flex_1()
                            .min_w(px(0.0))
                            .flex_row()
                            .items_center()
                            .px_1p5()
                            .py_0p5()
                            .rounded_sm()
                            .bg(button_surface)
                            .text_xs()
                            .text_color(heading_color)
                            .cursor_pointer()
                            .hover(move |s| s.bg(button_hover))
                            .on_click(self.listener(move |this, _, window, cx| {
                                this.dispatch(
                                    GitPanelAction::OpenBranchSwitcherForRepo(root_branch.clone()),
                                    window,
                                    cx,
                                );
                            }))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .truncate()
                                    .child(format!("⎇ {}", summary.branch)),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_shrink_0()
                            .flex_row()
                            .items_center()
                            .gap_0p5()
                            .when_some(header_sync, |row, sync_btn| {
                                row.child(
                                    Button::new(("git-header-sync-btn", slot))
                                        .xsmall()
                                        .ghost()
                                        .compact()
                                        .loading(syncing)
                                        .disabled(sync_btn.disabled)
                                        .label(sync_btn.label)
                                        .tooltip(sync_btn.tooltip)
                                        .on_click(self.listener(move |this, _, window, cx| {
                                            this.dispatch(
                                                GitPanelAction::TriggerGitSync(
                                                    root_sync.clone(),
                                                    None,
                                                    false,
                                                ),
                                                window,
                                                cx,
                                            );
                                        })),
                                )
                            })
                            .child(self.render_git_section_tabs(view, cx))
                            .child(self.render_refresh_button(slot))
                            .child(self.render_git_more_actions_menu(view)),
                    ),
            )
            .children(self.render_git_remote_notice(view, cx))
    }

    fn render_refresh_button(&self, slot: usize) -> Button {
        Button::new(("git-refresh-btn", slot))
            .xsmall()
            .ghost()
            .compact()
            .label("↻")
            .tooltip(tr!("common.refresh"))
            .on_click(self.listener(|host, _, window, cx| {
                host.dispatch(GitPanelAction::RefreshGit, window, cx);
            }))
    }

    fn render_git_more_actions_menu(&self, view: &GitRepoModel) -> impl IntoElement {
        let workspace = self.host();
        let busy = view
            .operation_status
            .as_ref()
            .is_some_and(GitOperationStatus::is_busy);
        let flags = GitMenuFlags::from_summary(&view.summary, !view.stashes.is_empty(), busy);
        let git_cfg = self.model.git_settings.clone();
        let repo_root = view.root();
        let slot = view.ui_slot;

        Button::new(("git-more-actions-btn", slot))
            .xsmall()
            .ghost()
            .label("···")
            .tooltip(tr!("git.header.more_actions"))
            .disabled(busy)
            .dropdown_menu(move |menu, _, _| {
                // A command menu: its checked rows are setting toggles, not a
                // current value, so it opens at Sync / Pull, not on a toggle.
                let menu = menu.scroll_to_checked(false);
                let menu = append_sync_pull_menu(menu, &workspace, &repo_root, &flags);
                let menu = append_push_fetch_menu(menu, &workspace, &repo_root, &flags, &git_cfg);
                let menu = append_branch_stash_menu(menu, &workspace, &repo_root, &flags);
                let menu = append_commit_changes_menu(menu, &workspace, &repo_root, &flags);
                append_git_settings_menu(menu, &workspace, &git_cfg)
            })
    }

    fn render_git_remote_notice(&self, view: &GitRepoModel, cx: &App) -> Option<Div> {
        let theme = cx.theme();
        let message = view
            .operation_status
            .as_ref()
            .and_then(GitOperationStatus::panel_notice)?;
        let cancellable = view
            .operation_status
            .as_ref()
            .is_some_and(GitOperationStatus::is_remote_running);
        let root = view.root();
        Some(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(
                    div()
                        .id(("git-remote-notice", view.ui_slot))
                        .flex_1()
                        .min_w(px(0.0))
                        .max_h(px(72.0))
                        .overflow_y_scroll()
                        .child(message),
                )
                .when(cancellable, |row| {
                    row.child(
                        Button::new(("git-remote-cancel", view.ui_slot))
                            .xsmall()
                            .ghost()
                            .compact()
                            .label(tr!("common.cancel"))
                            .tooltip(tr!("git.header.stop_this_git_operation"))
                            .on_click(self.listener(move |this, _, window, cx| {
                                this.dispatch(
                                    GitPanelAction::CancelGitRemoteOperation(&root),
                                    window,
                                    cx,
                                );
                            })),
                    )
                }),
        )
    }
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "Compact menu enablement snapshot derived from RepoSummary"
)]
struct GitMenuFlags {
    can_merge: bool,
    has_upstream: bool,
    can_pull: bool,
    can_push: bool,
    can_amend: bool,
    can_undo: bool,
    has_stashes: bool,
}

impl GitMenuFlags {
    const fn from_summary(summary: &RepoSummary, has_stashes: bool, busy: bool) -> Self {
        let can_merge = !(summary.detached
            || summary.in_merge
            || summary.in_rebase
            || !summary.conflicted.is_empty());
        let has_upstream = summary.upstream.is_some();
        Self {
            can_merge,
            has_upstream,
            can_pull: can_merge && has_upstream,
            can_push: !summary.detached && !summary.in_merge && !summary.in_rebase,
            can_amend: can_merge && !summary.unborn && !summary.head_is_pushed() && !busy,
            can_undo: can_merge && super::commit::can_undo_last_commit(summary, busy),
            has_stashes,
        }
    }
}

/// Click handler that runs `action` on the repository at `root`.
fn on_repo(
    host: &GitPanelHost,
    root: &Path,
    action: impl Fn(PathBuf) -> GitPanelAction<'static> + 'static,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let root = root.to_path_buf();
    host.on_click(move || action(root.clone()))
}

fn append_sync_pull_menu(
    menu: PopupMenu,
    workspace: &GitPanelHost,
    repo_root: &Path,
    flags: &GitMenuFlags,
) -> PopupMenu {
    menu.item(
        PopupMenuItem::new(tr!("git.header.sync"))
            .disabled(!flags.can_merge)
            .on_click(on_repo(workspace, repo_root, |root| {
                GitPanelAction::TriggerGitSync(root, None, false)
            })),
    )
    .item(
        PopupMenuItem::new(tr!("git.header.sync_rebase"))
            .disabled(!flags.can_merge)
            .on_click(on_repo(workspace, repo_root, |root| {
                GitPanelAction::TriggerGitSync(root, Some(true), false)
            })),
    )
    .separator()
    .item(
        PopupMenuItem::new(tr!("git.header.pull"))
            .disabled(!flags.can_pull)
            .on_click(on_repo(workspace, repo_root, |root| {
                GitPanelAction::TriggerGitPull(root, None)
            })),
    )
    .item(
        PopupMenuItem::new(tr!("git.header.pull_rebase"))
            .disabled(!flags.can_pull)
            .on_click(on_repo(workspace, repo_root, |root| {
                GitPanelAction::TriggerGitPull(root, Some(true))
            })),
    )
}

fn append_push_fetch_menu(
    menu: PopupMenu,
    workspace: &GitPanelHost,
    repo_root: &Path,
    flags: &GitMenuFlags,
    git_cfg: &GitSettings,
) -> PopupMenu {
    let has_upstream = flags.has_upstream;
    let mut menu = menu.item(
        PopupMenuItem::new(if has_upstream {
            tr!("git.header.push")
        } else {
            tr!("git.shared.publish_branch")
        })
        .disabled(!flags.can_push)
        .on_click(on_repo(workspace, repo_root, move |root| {
            let op = if has_upstream {
                GitRemoteOperation::Push {
                    force: ForcePushMode::None,
                }
            } else {
                GitRemoteOperation::Publish
            };
            GitPanelAction::RunGitRemote(root, op)
        })),
    );

    if let Some(force_push) = force_push_item(git_cfg, has_upstream) {
        let force_mode = force_push.mode;
        menu = menu.item(
            PopupMenuItem::new(force_push.label)
                .disabled(!flags.can_push)
                .on_click(on_repo(workspace, repo_root, move |root| {
                    GitPanelAction::RunGitRemote(
                        root,
                        GitRemoteOperation::Push { force: force_mode },
                    )
                })),
        );
    }

    menu.item(
        PopupMenuItem::new(tr!("git.header.fetch")).on_click(on_repo(
            workspace,
            repo_root,
            |root| {
                GitPanelAction::RunGitRemote(
                    root,
                    GitRemoteOperation::Fetch {
                        all: false,
                        prune: false,
                    },
                )
            },
        )),
    )
    .item(
        PopupMenuItem::new(tr!("git.header.fetch_prune")).on_click(on_repo(
            workspace,
            repo_root,
            |root| {
                GitPanelAction::RunGitRemote(
                    root,
                    GitRemoteOperation::Fetch {
                        all: true,
                        prune: true,
                    },
                )
            },
        )),
    )
}

fn append_branch_stash_menu(
    menu: PopupMenu,
    workspace: &GitPanelHost,
    repo_root: &Path,
    flags: &GitMenuFlags,
) -> PopupMenu {
    menu.separator()
        .item(
            PopupMenuItem::new(tr!("git.header.merge_branch"))
                .disabled(!flags.can_merge)
                .on_click(on_repo(
                    workspace,
                    repo_root,
                    GitPanelAction::OpenMergePicker,
                )),
        )
        .item(
            PopupMenuItem::new(tr!("git.header.create_branch")).on_click(on_repo(
                workspace,
                repo_root,
                |root| GitPanelAction::OpenCreateBranch(root, None),
            )),
        )
        .item(
            PopupMenuItem::new(tr!("git.header.create_branch_from")).on_click(on_repo(
                workspace,
                repo_root,
                GitPanelAction::OpenCreateBranchFromPicker,
            )),
        )
        .separator()
        .item(
            PopupMenuItem::new(tr!("git.header.stash")).on_click(on_repo(
                workspace,
                repo_root,
                |root| {
                    GitPanelAction::StashPushOptions(
                        root,
                        StashOptions {
                            message: None,
                            include_untracked: false,
                            staged_only: false,
                        },
                    )
                },
            )),
        )
        .item(
            PopupMenuItem::new(tr!("git.header.stash_include_untracked")).on_click(on_repo(
                workspace,
                repo_root,
                GitPanelAction::StashPush,
            )),
        )
        .item(
            PopupMenuItem::new(tr!("git.header.pop_latest_stash"))
                .disabled(!flags.has_stashes)
                .on_click(on_repo(workspace, repo_root, GitPanelAction::StashPop)),
        )
}

fn append_commit_changes_menu(
    menu: PopupMenu,
    workspace: &GitPanelHost,
    repo_root: &Path,
    flags: &GitMenuFlags,
) -> PopupMenu {
    menu.separator()
        .item(
            PopupMenuItem::new(tr!("git.shared.commit_amend"))
                .disabled(!flags.can_amend)
                .on_click(on_repo(workspace, repo_root, GitPanelAction::Amend)),
        )
        .item(
            PopupMenuItem::new(tr!("git.shared.undo_last_commit"))
                .disabled(!flags.can_undo)
                .on_click(on_repo(workspace, repo_root, |root| {
                    GitPanelAction::UndoLastCommit(root, false)
                })),
        )
        .item(
            PopupMenuItem::new(tr!("git.header.stage_all_changes")).on_click(on_repo(
                workspace,
                repo_root,
                GitPanelAction::StageAll,
            )),
        )
        .item(
            PopupMenuItem::new(tr!("git.header.unstage_all_changes")).on_click(on_repo(
                workspace,
                repo_root,
                GitPanelAction::UnstageAll,
            )),
        )
}

fn append_git_settings_menu(
    menu: PopupMenu,
    workspace: &GitPanelHost,
    git_cfg: &GitSettings,
) -> PopupMenu {
    menu.separator()
        .item(
            PopupMenuItem::new(tr!("git.header.auto_stash_on_pull_sync"))
                .checked(git_cfg.auto_stash)
                .on_click(workspace.on_click(|| GitPanelAction::ToggleAutoStash)),
        )
        .item(
            PopupMenuItem::new(tr!("git.header.rebase_when_sync"))
                .checked(git_cfg.rebase_when_sync)
                .on_click(workspace.on_click(|| GitPanelAction::ToggleRebaseWhenSync)),
        )
        .item(
            PopupMenuItem::new(tr!("git.header.smart_commit_stage_all"))
                .checked(git_cfg.enable_smart_commit)
                .on_click(workspace.on_click(|| GitPanelAction::ToggleEnableSmartCommit)),
        )
        .item(
            PopupMenuItem::new(tr!("git.header.confirm_before_sync"))
                .checked(git_cfg.confirm_sync)
                .on_click(workspace.on_click(|| GitPanelAction::ToggleConfirmSync)),
        )
        .item(
            PopupMenuItem::new(tr!("git.header.allow_force_push"))
                .checked(git_cfg.allow_force_push)
                .on_click(workspace.on_click(|| GitPanelAction::ToggleAllowForcePush)),
        )
        .item(
            PopupMenuItem::new(tr!("git.header.inline_git_blame"))
                .checked(git_cfg.inline_blame)
                .on_click(workspace.on_click(|| GitPanelAction::ToggleInlineBlame)),
        )
}
