use std::path::Path;

use super::model::GitRepoModel;
use super::view::GitPanelCx;
use super::{GitOperationStatus, GitRemoteOperation};
use crate::workspace::CresoWorkspace;
use creso_core::GitSettings;
use creso_git::{ForcePushMode, RepoSummary, StashOptions};
use gpui_kit::component::{
    ActiveTheme, Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    menu::{DropdownMenu, PopupMenu, PopupMenuItem},
};
use gpui_kit::{
    App, Div, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    WeakEntity, div, prelude::FluentBuilder as _, px,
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
            "Rebase in progress"
        } else {
            "Merge in progress"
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
                        this.git_continue_rebase_async(root_continue.clone(), window, cx);
                    }))
                    .child("Continue"),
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
                    this.git_abort_operation_async(root_abort.clone(), window, cx);
                }))
                .child("Abort"),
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
                                this.open_branch_switcher_for_repo(root_branch.clone(), window, cx);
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
                                            this.trigger_git_sync(
                                                root_sync.clone(),
                                                None,
                                                false,
                                                window,
                                                cx,
                                            );
                                        })),
                                )
                            })
                            .child(self.render_git_section_tabs(view, cx))
                            .child(
                                Button::new(("git-refresh-btn", slot))
                                    .xsmall()
                                    .ghost()
                                    .compact()
                                    .label("↻")
                                    .tooltip("Refresh")
                                    .on_click(self.listener(|this, _, window, cx| {
                                        this.refresh_git_async(window, cx);
                                    })),
                            )
                            .child(self.render_git_more_actions_menu(view)),
                    ),
            )
            .children(self.render_git_remote_notice(view, cx))
    }

    fn render_git_more_actions_menu(&self, view: &GitRepoModel) -> impl IntoElement {
        let workspace = self.workspace();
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
            .tooltip("More Actions…")
            .disabled(busy)
            .dropdown_menu(move |menu, _, _| {
                let menu = append_sync_pull_menu(menu, &workspace, &repo_root, &flags);
                let menu = append_push_fetch_menu(menu, &workspace, &repo_root, &flags, &git_cfg);
                let menu = append_branch_stash_menu(menu, &workspace, &repo_root, &flags);
                let menu = append_commit_changes_menu(menu, &workspace, &repo_root, &flags);
                append_git_settings_menu(menu, &workspace, &git_cfg)
            })
    }

    fn render_git_remote_notice(&self, view: &GitRepoModel, cx: &App) -> Option<Div> {
        let theme = cx.theme();
        let (message, is_error) = match &view.operation_status {
            Some(
                GitOperationStatus::Queued(message) | GitOperationStatus::Running { message, .. },
            ) => ((*message).to_owned(), false),
            Some(GitOperationStatus::Cancelled) => (String::from("Cancelled"), false),
            Some(GitOperationStatus::Finished(Err(error))) => (error.clone(), true),
            Some(GitOperationStatus::Finished(Ok(_))) | None => return None,
        };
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
                .text_color(if is_error {
                    theme.danger
                } else {
                    theme.muted_foreground
                })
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
                            .label("Cancel")
                            .tooltip("Stop this Git operation")
                            .on_click(self.listener(move |this, _, _, cx| {
                                this.cancel_git_remote_operation(&root, cx);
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
    can_amend_or_undo: bool,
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
            can_amend_or_undo: can_merge && !(has_upstream && summary.ahead == 0) && !busy,
            has_stashes,
        }
    }
}

fn append_sync_pull_menu(
    menu: PopupMenu,
    workspace: &WeakEntity<CresoWorkspace>,
    repo_root: &Path,
    flags: &GitMenuFlags,
) -> PopupMenu {
    menu.item(
        PopupMenuItem::new("Sync")
            .disabled(!flags.can_merge)
            .on_click({
                let ws = workspace.clone();
                let root = repo_root.to_path_buf();
                move |_, window, cx| {
                    let _ = ws.update(cx, |this, cx| {
                        this.trigger_git_sync(root.clone(), None, false, window, cx);
                    });
                }
            }),
    )
    .item(
        PopupMenuItem::new("Sync (Rebase)")
            .disabled(!flags.can_merge)
            .on_click({
                let ws = workspace.clone();
                let root = repo_root.to_path_buf();
                move |_, window, cx| {
                    let _ = ws.update(cx, |this, cx| {
                        this.trigger_git_sync(root.clone(), Some(true), false, window, cx);
                    });
                }
            }),
    )
    .separator()
    .item(
        PopupMenuItem::new("Pull")
            .disabled(!flags.can_pull)
            .on_click({
                let ws = workspace.clone();
                let root = repo_root.to_path_buf();
                move |_, window, cx| {
                    let _ = ws.update(cx, |this, cx| {
                        this.trigger_git_pull(root.clone(), None, window, cx);
                    });
                }
            }),
    )
    .item(
        PopupMenuItem::new("Pull (Rebase)")
            .disabled(!flags.can_pull)
            .on_click({
                let ws = workspace.clone();
                let root = repo_root.to_path_buf();
                move |_, window, cx| {
                    let _ = ws.update(cx, |this, cx| {
                        this.trigger_git_pull(root.clone(), Some(true), window, cx);
                    });
                }
            }),
    )
}

fn append_push_fetch_menu(
    menu: PopupMenu,
    workspace: &WeakEntity<CresoWorkspace>,
    repo_root: &Path,
    flags: &GitMenuFlags,
    git_cfg: &GitSettings,
) -> PopupMenu {
    let has_upstream = flags.has_upstream;
    let force_mode = if git_cfg.use_force_push_with_lease {
        ForcePushMode::ForceWithLeaseIfIncludes
    } else {
        ForcePushMode::Force
    };
    let mut menu = menu.item(
        PopupMenuItem::new(if has_upstream {
            "Push"
        } else {
            "Publish Branch"
        })
        .disabled(!flags.can_push)
        .on_click({
            let ws = workspace.clone();
            let root = repo_root.to_path_buf();
            move |_, window, cx| {
                let _ = ws.update(cx, |this, cx| {
                    let op = if has_upstream {
                        GitRemoteOperation::Push {
                            force: ForcePushMode::None,
                        }
                    } else {
                        GitRemoteOperation::Publish
                    };
                    this.run_git_remote_async(root.clone(), op, window, cx);
                });
            }
        }),
    );

    if has_upstream {
        menu = menu.item(
            PopupMenuItem::new("Push (Force with Lease)")
                .disabled(!flags.can_push)
                .on_click({
                    let ws = workspace.clone();
                    let root = repo_root.to_path_buf();
                    move |_, window, cx| {
                        let _ = ws.update(cx, |this, cx| {
                            this.run_git_remote_async(
                                root.clone(),
                                GitRemoteOperation::Push { force: force_mode },
                                window,
                                cx,
                            );
                        });
                    }
                }),
        );
    }

    menu.item(PopupMenuItem::new("Fetch").on_click({
        let ws = workspace.clone();
        let root = repo_root.to_path_buf();
        move |_, window, cx| {
            let _ = ws.update(cx, |this, cx| {
                this.run_git_remote_async(
                    root.clone(),
                    GitRemoteOperation::Fetch {
                        all: false,
                        prune: false,
                    },
                    window,
                    cx,
                );
            });
        }
    }))
    .item(PopupMenuItem::new("Fetch (Prune)").on_click({
        let ws = workspace.clone();
        let root = repo_root.to_path_buf();
        move |_, window, cx| {
            let _ = ws.update(cx, |this, cx| {
                this.run_git_remote_async(
                    root.clone(),
                    GitRemoteOperation::Fetch {
                        all: true,
                        prune: true,
                    },
                    window,
                    cx,
                );
            });
        }
    }))
}

fn append_branch_stash_menu(
    menu: PopupMenu,
    workspace: &WeakEntity<CresoWorkspace>,
    repo_root: &Path,
    flags: &GitMenuFlags,
) -> PopupMenu {
    menu.separator()
        .item(
            PopupMenuItem::new("Merge Branch…")
                .disabled(!flags.can_merge)
                .on_click({
                    let ws = workspace.clone();
                    let root = repo_root.to_path_buf();
                    move |_, window, cx| {
                        let _ = ws.update(cx, |this, cx| {
                            this.open_merge_picker(root.clone(), window, cx);
                        });
                    }
                }),
        )
        .item(PopupMenuItem::new("Create Branch…").on_click({
            let ws = workspace.clone();
            let root = repo_root.to_path_buf();
            move |_, window, cx| {
                let _ = ws.update(cx, |this, cx| {
                    this.open_create_branch(root.clone(), None, window, cx);
                });
            }
        }))
        .item(PopupMenuItem::new("Create Branch From…").on_click({
            let ws = workspace.clone();
            let root = repo_root.to_path_buf();
            move |_, window, cx| {
                let _ = ws.update(cx, |this, cx| {
                    this.open_create_branch_from_picker(root.clone(), window, cx);
                });
            }
        }))
        .separator()
        .item(PopupMenuItem::new("Stash").on_click({
            let ws = workspace.clone();
            let root = repo_root.to_path_buf();
            move |_, window, cx| {
                let _ = ws.update(cx, |this, cx| {
                    this.git_stash_push_options_async(
                        root.clone(),
                        StashOptions {
                            message: None,
                            include_untracked: false,
                            staged_only: false,
                        },
                        window,
                        cx,
                    );
                });
            }
        }))
        .item(PopupMenuItem::new("Stash (Include Untracked)").on_click({
            let ws = workspace.clone();
            let root = repo_root.to_path_buf();
            move |_, window, cx| {
                let _ = ws.update(cx, |this, cx| {
                    this.git_stash_push_async(root.clone(), window, cx);
                });
            }
        }))
        .item(
            PopupMenuItem::new("Pop Latest Stash")
                .disabled(!flags.has_stashes)
                .on_click({
                    let ws = workspace.clone();
                    let root = repo_root.to_path_buf();
                    move |_, window, cx| {
                        let _ = ws.update(cx, |this, cx| {
                            this.git_stash_pop_async(root.clone(), window, cx);
                        });
                    }
                }),
        )
}

fn append_commit_changes_menu(
    menu: PopupMenu,
    workspace: &WeakEntity<CresoWorkspace>,
    repo_root: &Path,
    flags: &GitMenuFlags,
) -> PopupMenu {
    menu.separator()
        .item(
            PopupMenuItem::new("Commit (Amend)")
                .disabled(!flags.can_amend_or_undo)
                .on_click({
                    let ws = workspace.clone();
                    let root = repo_root.to_path_buf();
                    move |_, window, cx| {
                        let _ = ws.update(cx, |this, cx| {
                            this.git_amend_async(root.clone(), window, cx);
                        });
                    }
                }),
        )
        .item(
            PopupMenuItem::new("Undo Last Commit")
                .disabled(!flags.can_amend_or_undo)
                .on_click({
                    let ws = workspace.clone();
                    let root = repo_root.to_path_buf();
                    move |_, window, cx| {
                        let _ = ws.update(cx, |this, cx| {
                            this.git_undo_last_commit_async(root.clone(), false, window, cx);
                        });
                    }
                }),
        )
        .item(PopupMenuItem::new("Stage All Changes").on_click({
            let ws = workspace.clone();
            let root = repo_root.to_path_buf();
            move |_, window, cx| {
                let _ = ws.update(cx, |this, cx| {
                    this.git_stage_all_async(root.clone(), window, cx);
                });
            }
        }))
        .item(PopupMenuItem::new("Unstage All Changes").on_click({
            let ws = workspace.clone();
            let root = repo_root.to_path_buf();
            move |_, window, cx| {
                let _ = ws.update(cx, |this, cx| {
                    this.git_unstage_all_async(root.clone(), window, cx);
                });
            }
        }))
}

fn append_git_settings_menu(
    menu: PopupMenu,
    workspace: &WeakEntity<CresoWorkspace>,
    git_cfg: &GitSettings,
) -> PopupMenu {
    menu.separator()
        .item(
            PopupMenuItem::new("Auto-Stash on Pull / Sync")
                .checked(git_cfg.auto_stash)
                .on_click({
                    let ws = workspace.clone();
                    move |_, _, cx| {
                        let _ = ws.update(cx, |this, cx| {
                            this.config.git.auto_stash = !this.config.git.auto_stash;
                            this.persist_config_async(cx);
                            cx.notify();
                        });
                    }
                }),
        )
        .item(
            PopupMenuItem::new("Rebase When Sync")
                .checked(git_cfg.rebase_when_sync)
                .on_click({
                    let ws = workspace.clone();
                    move |_, _, cx| {
                        let _ = ws.update(cx, |this, cx| {
                            this.config.git.rebase_when_sync = !this.config.git.rebase_when_sync;
                            this.persist_config_async(cx);
                            cx.notify();
                        });
                    }
                }),
        )
        .item(
            PopupMenuItem::new("Smart Commit (Stage All)")
                .checked(git_cfg.enable_smart_commit)
                .on_click({
                    let ws = workspace.clone();
                    move |_, _, cx| {
                        let _ = ws.update(cx, |this, cx| {
                            this.config.git.enable_smart_commit =
                                !this.config.git.enable_smart_commit;
                            this.persist_config_async(cx);
                            cx.notify();
                        });
                    }
                }),
        )
        .item(
            PopupMenuItem::new("Confirm Before Sync")
                .checked(git_cfg.confirm_sync)
                .on_click({
                    let ws = workspace.clone();
                    move |_, _, cx| {
                        let _ = ws.update(cx, |this, cx| {
                            this.config.git.confirm_sync = !this.config.git.confirm_sync;
                            this.persist_config_async(cx);
                            cx.notify();
                        });
                    }
                }),
        )
        .item(
            PopupMenuItem::new("Inline Git Blame")
                .checked(git_cfg.inline_blame)
                .on_click({
                    let ws = workspace.clone();
                    move |_, window, cx| {
                        let _ = ws.update(cx, |this, cx| {
                            this.toggle_inline_blame(window, cx);
                        });
                    }
                }),
        )
}
