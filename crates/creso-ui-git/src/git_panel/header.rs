use crate::git_panel::host::GitPanelAction;
use crate::git_panel::host::GitPanelHost;
use std::path::Path;

use super::force_push::force_push_item;
use super::model::GitRepoModel;
use super::view::GitPanelCx;
use super::{GitOperationStatus, GitRemoteOperation};
use creso_core::GitSettings;
use creso_git::{ForcePushMode, RepoSummary, StashOptions};
use gpui_kit::component::{
    ActiveTheme, Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    menu::{DropdownMenu, PopupMenu, PopupMenuItem},
};
use gpui_kit::{
    App, Div, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    div, prelude::FluentBuilder as _, px,
};

impl GitPanelCx<'_> {
    pub(super) fn render_git_operation_banner(&self, view: &GitRepoModel, cx: &App) -> Option<Div> {
        let summary = &*view.summary;
        if !summary.in_merge && !summary.in_rebase {
            return None;
        }
        let slot = view.ui_slot;
        let root_continue = view.root();
        let root_abort = view.root();
        let theme = cx.theme();
        let danger = theme.danger;
        let danger_fg = theme.danger_foreground;
        let button_surface = theme.secondary;
        let button_text = theme.secondary_foreground;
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
            row = row.child(
                div()
                    .id(("git-continue-rebase", slot))
                    .px_2()
                    .py_0p5()
                    .rounded_sm()
                    .bg(button_surface)
                    .text_xs()
                    .text_color(button_text)
                    .cursor_pointer()
                    .on_click(self.listener(move |this, _, window, cx| {
                        this.dispatch(
                            GitPanelAction::ContinueRebase(root_continue.clone()),
                            window,
                            cx,
                        );
                    }))
                    .child(tr!("common.continue")),
            );
        }
        row = row.child(
            div()
                .id(("git-abort-operation", slot))
                .px_2()
                .py_0p5()
                .rounded_sm()
                .bg(danger)
                .text_xs()
                .text_color(danger_fg)
                .cursor_pointer()
                .on_click(self.listener(move |this, _, window, cx| {
                    this.dispatch(
                        GitPanelAction::AbortOperation(root_abort.clone()),
                        window,
                        cx,
                    );
                }))
                .child(tr!("git.header.abort")),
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

fn append_sync_pull_menu(
    menu: PopupMenu,
    workspace: &GitPanelHost,
    repo_root: &Path,
    flags: &GitMenuFlags,
) -> PopupMenu {
    menu.item(
        PopupMenuItem::new(tr!("git.header.sync"))
            .disabled(!flags.can_merge)
            .on_click({
                let ws = workspace.clone();
                let root = repo_root.to_path_buf();
                move |_, window, cx| {
                    ws.dispatch(
                        GitPanelAction::TriggerGitSync(root.clone(), None, false),
                        window,
                        cx,
                    );
                }
            }),
    )
    .item(
        PopupMenuItem::new(tr!("git.header.sync_rebase"))
            .disabled(!flags.can_merge)
            .on_click({
                let ws = workspace.clone();
                let root = repo_root.to_path_buf();
                move |_, window, cx| {
                    ws.dispatch(
                        GitPanelAction::TriggerGitSync(root.clone(), Some(true), false),
                        window,
                        cx,
                    );
                }
            }),
    )
    .separator()
    .item(
        PopupMenuItem::new(tr!("git.header.pull"))
            .disabled(!flags.can_pull)
            .on_click({
                let ws = workspace.clone();
                let root = repo_root.to_path_buf();
                move |_, window, cx| {
                    ws.dispatch(
                        GitPanelAction::TriggerGitPull(root.clone(), None),
                        window,
                        cx,
                    );
                }
            }),
    )
    .item(
        PopupMenuItem::new(tr!("git.header.pull_rebase"))
            .disabled(!flags.can_pull)
            .on_click({
                let ws = workspace.clone();
                let root = repo_root.to_path_buf();
                move |_, window, cx| {
                    ws.dispatch(
                        GitPanelAction::TriggerGitPull(root.clone(), Some(true)),
                        window,
                        cx,
                    );
                }
            }),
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
        .on_click({
            let ws = workspace.clone();
            let root = repo_root.to_path_buf();
            move |_, window, cx| {
                let op = if has_upstream {
                    GitRemoteOperation::Push {
                        force: ForcePushMode::None,
                    }
                } else {
                    GitRemoteOperation::Publish
                };
                ws.dispatch(GitPanelAction::RunGitRemote(root.clone(), op), window, cx);
            }
        }),
    );

    if let Some(force_push) = force_push_item(git_cfg, has_upstream) {
        let force_mode = force_push.mode;
        menu = menu.item(
            PopupMenuItem::new(force_push.label)
                .disabled(!flags.can_push)
                .on_click({
                    let ws = workspace.clone();
                    let root = repo_root.to_path_buf();
                    move |_, window, cx| {
                        ws.dispatch(
                            GitPanelAction::RunGitRemote(
                                root.clone(),
                                GitRemoteOperation::Push { force: force_mode },
                            ),
                            window,
                            cx,
                        );
                    }
                }),
        );
    }

    menu.item(PopupMenuItem::new(tr!("git.header.fetch")).on_click({
        let ws = workspace.clone();
        let root = repo_root.to_path_buf();
        move |_, window, cx| {
            ws.dispatch(
                GitPanelAction::RunGitRemote(
                    root.clone(),
                    GitRemoteOperation::Fetch {
                        all: false,
                        prune: false,
                    },
                ),
                window,
                cx,
            );
        }
    }))
    .item(PopupMenuItem::new(tr!("git.header.fetch_prune")).on_click({
        let ws = workspace.clone();
        let root = repo_root.to_path_buf();
        move |_, window, cx| {
            ws.dispatch(
                GitPanelAction::RunGitRemote(
                    root.clone(),
                    GitRemoteOperation::Fetch {
                        all: true,
                        prune: true,
                    },
                ),
                window,
                cx,
            );
        }
    }))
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
                .on_click({
                    let ws = workspace.clone();
                    let root = repo_root.to_path_buf();
                    move |_, window, cx| {
                        ws.dispatch(GitPanelAction::OpenMergePicker(root.clone()), window, cx);
                    }
                }),
        )
        .item(
            PopupMenuItem::new(tr!("git.header.create_branch")).on_click({
                let ws = workspace.clone();
                let root = repo_root.to_path_buf();
                move |_, window, cx| {
                    ws.dispatch(
                        GitPanelAction::OpenCreateBranch(root.clone(), None),
                        window,
                        cx,
                    );
                }
            }),
        )
        .item(
            PopupMenuItem::new(tr!("git.header.create_branch_from")).on_click({
                let ws = workspace.clone();
                let root = repo_root.to_path_buf();
                move |_, window, cx| {
                    ws.dispatch(
                        GitPanelAction::OpenCreateBranchFromPicker(root.clone()),
                        window,
                        cx,
                    );
                }
            }),
        )
        .separator()
        .item(PopupMenuItem::new(tr!("git.header.stash")).on_click({
            let ws = workspace.clone();
            let root = repo_root.to_path_buf();
            move |_, window, cx| {
                ws.dispatch(
                    GitPanelAction::StashPushOptions(
                        root.clone(),
                        StashOptions {
                            message: None,
                            include_untracked: false,
                            staged_only: false,
                        },
                    ),
                    window,
                    cx,
                );
            }
        }))
        .item(
            PopupMenuItem::new(tr!("git.header.stash_include_untracked")).on_click({
                let ws = workspace.clone();
                let root = repo_root.to_path_buf();
                move |_, window, cx| {
                    ws.dispatch(GitPanelAction::StashPush(root.clone()), window, cx);
                }
            }),
        )
        .item(
            PopupMenuItem::new(tr!("git.header.pop_latest_stash"))
                .disabled(!flags.has_stashes)
                .on_click({
                    let ws = workspace.clone();
                    let root = repo_root.to_path_buf();
                    move |_, window, cx| {
                        ws.dispatch(GitPanelAction::StashPop(root.clone()), window, cx);
                    }
                }),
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
                .on_click({
                    let ws = workspace.clone();
                    let root = repo_root.to_path_buf();
                    move |_, window, cx| {
                        ws.dispatch(GitPanelAction::Amend(root.clone()), window, cx);
                    }
                }),
        )
        .item(
            PopupMenuItem::new(tr!("git.shared.undo_last_commit"))
                .disabled(!flags.can_undo)
                .on_click({
                    let ws = workspace.clone();
                    let root = repo_root.to_path_buf();
                    move |_, window, cx| {
                        ws.dispatch(
                            GitPanelAction::UndoLastCommit(root.clone(), false),
                            window,
                            cx,
                        );
                    }
                }),
        )
        .item(
            PopupMenuItem::new(tr!("git.header.stage_all_changes")).on_click({
                let ws = workspace.clone();
                let root = repo_root.to_path_buf();
                move |_, window, cx| {
                    ws.dispatch(GitPanelAction::StageAll(root.clone()), window, cx);
                }
            }),
        )
        .item(
            PopupMenuItem::new(tr!("git.header.unstage_all_changes")).on_click({
                let ws = workspace.clone();
                let root = repo_root.to_path_buf();
                move |_, window, cx| {
                    ws.dispatch(GitPanelAction::UnstageAll(root.clone()), window, cx);
                }
            }),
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
                .on_click({
                    let ws = workspace.clone();
                    move |_, window, cx| {
                        ws.dispatch(GitPanelAction::ToggleAutoStash, window, cx);
                    }
                }),
        )
        .item(
            PopupMenuItem::new(tr!("git.header.rebase_when_sync"))
                .checked(git_cfg.rebase_when_sync)
                .on_click({
                    let ws = workspace.clone();
                    move |_, window, cx| {
                        ws.dispatch(GitPanelAction::ToggleRebaseWhenSync, window, cx);
                    }
                }),
        )
        .item(
            PopupMenuItem::new(tr!("git.header.smart_commit_stage_all"))
                .checked(git_cfg.enable_smart_commit)
                .on_click({
                    let ws = workspace.clone();
                    move |_, window, cx| {
                        ws.dispatch(GitPanelAction::ToggleEnableSmartCommit, window, cx);
                    }
                }),
        )
        .item(
            PopupMenuItem::new(tr!("git.header.confirm_before_sync"))
                .checked(git_cfg.confirm_sync)
                .on_click({
                    let ws = workspace.clone();
                    move |_, window, cx| {
                        ws.dispatch(GitPanelAction::ToggleConfirmSync, window, cx);
                    }
                }),
        )
        .item(
            PopupMenuItem::new(tr!("git.header.allow_force_push"))
                .checked(git_cfg.allow_force_push)
                .on_click({
                    let ws = workspace.clone();
                    move |_, window, cx| {
                        ws.dispatch(GitPanelAction::ToggleAllowForcePush, window, cx);
                    }
                }),
        )
        .item(
            PopupMenuItem::new(tr!("git.header.inline_git_blame"))
                .checked(git_cfg.inline_blame)
                .on_click({
                    let ws = workspace.clone();
                    move |_, window, cx| {
                        ws.dispatch(GitPanelAction::ToggleInlineBlame, window, cx);
                    }
                }),
        )
}
