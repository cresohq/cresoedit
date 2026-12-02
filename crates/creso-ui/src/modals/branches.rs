//! Branch selection and branch creation from an explicit starting point.

use std::path::{Path, PathBuf};

use creso_git::BranchInfo;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::{ActiveTheme, Disableable as _, Sizable as _};
use gpui_kit::{
    AppContext as _, Context, Div, Entity, InteractiveElement, IntoElement, ParentElement,
    ScrollHandle, StatefulInteractiveElement, Styled, Subscription, Window, div,
    prelude::FluentBuilder as _, px,
};

use super::{ActiveModal, CresoWorkspace};

#[derive(Clone)]
pub(crate) enum BranchPickerMode {
    Switch,
    Merge { target: String, root: PathBuf },
    CreateFrom,
}

pub(crate) struct BranchCreation {
    input: Entity<InputState>,
    start_point: Option<String>,
    repo_root: PathBuf,
    _subscription: Subscription,
}

impl CresoWorkspace {
    fn branch_modal_repo_label(&self, repo_root: &Path) -> Option<String> {
        self.git_submodules
            .iter()
            .find(|sub| sub.repo.root() == repo_root)
            .map(|sub| sub.rel_path.clone())
    }

    pub(crate) fn filtered_branches(&self, query: &str) -> impl Iterator<Item = &BranchInfo> {
        let query = query.trim().to_lowercase();
        let (merging, branches) = match &self.active_modal {
            Some(ActiveModal::BranchSwitcher {
                mode, repo_root, ..
            }) => (
                matches!(mode, BranchPickerMode::Merge { .. }),
                self.git_branches_for_root(repo_root),
            ),
            _ => (false, self.git_branches.as_slice()),
        };
        branches.iter().filter(move |branch| {
            !(merging && branch.is_current)
                && (query.is_empty()
                    || branch.name.to_lowercase().contains(&query)
                    || branch.last_commit_subject.to_lowercase().contains(&query))
        })
    }

    pub(crate) fn open_branch_switcher(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(root) = self.root_git_repo_root() else {
            return;
        };
        self.open_branch_switcher_for_repo(root, window, cx);
    }

    pub(crate) fn open_branch_switcher_for_repo(
        &mut self,
        repo_root: PathBuf,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.open_branch_picker(repo_root, BranchPickerMode::Switch, window, cx);
    }

    pub(crate) fn open_create_branch_from_picker(
        &mut self,
        repo_root: PathBuf,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if !self.has_git_repo(&repo_root) {
            return;
        }
        self.open_branch_picker(repo_root, BranchPickerMode::CreateFrom, window, cx);
    }

    pub(crate) fn open_merge_picker(
        &mut self,
        repo_root: PathBuf,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(summary) = self.git_summary_for_root(&repo_root) else {
            return;
        };
        if summary.detached
            || summary.in_merge
            || summary.in_rebase
            || !summary.conflicted.is_empty()
        {
            return;
        }
        let mode = BranchPickerMode::Merge {
            target: summary.branch.clone(),
            root: repo_root.clone(),
        };
        self.open_branch_picker(repo_root, mode, window, cx);
    }

    fn open_branch_picker(
        &mut self,
        repo_root: PathBuf,
        mode: BranchPickerMode,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.git_worktree.root.is_some() {
            return;
        }
        self.git_worktree.error = None;
        // Pull all remotes when opening the picker so ahead/behind on other branches is current
        // without depending on the infrequent background full-fetch timer.
        self.refresh_repo_remotes_for_branch_picker_async(repo_root.clone(), window, cx);
        let placeholder = match mode {
            BranchPickerMode::Switch => "Search branches…",
            BranchPickerMode::Merge { .. } => "Search for the branch to merge…",
            BranchPickerMode::CreateFrom => "Search for the starting branch…",
        };
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let subscription = cx.subscribe_in(
            &input,
            window,
            |this, state, event: &InputEvent, window, cx| {
                let Some(ActiveModal::BranchSwitcher {
                    selected_index,
                    scroll,
                    ..
                }) = &mut this.active_modal
                else {
                    return;
                };
                match event {
                    InputEvent::Change => {
                        this.git_worktree.error = None;
                        *selected_index = 0;
                        scroll.scroll_to_item(0);
                        cx.notify();
                    }
                    InputEvent::PressEnter { .. } => {
                        let index = *selected_index;
                        let query = state.read(cx).value();
                        let branch = this
                            .filtered_branches(&query)
                            .take(index.saturating_add(1))
                            .last()
                            .cloned();
                        if let Some(branch) = branch {
                            this.choose_branch_from_picker(branch, window, cx);
                        }
                    }
                    InputEvent::Focus | InputEvent::Blur => {}
                }
            },
        );

        self.cancel_theme_preview(window, cx);
        input.update(cx, |state, cx| state.focus(window, cx));
        self.active_modal = Some(ActiveModal::BranchSwitcher {
            input,
            selected_index: 0,
            scroll: ScrollHandle::new(),
            mode,
            repo_root,
            _subscription: subscription,
        });
        cx.notify();
    }

    fn choose_branch_from_picker(
        &mut self,
        branch: BranchInfo,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        match &self.active_modal {
            Some(ActiveModal::BranchSwitcher {
                mode: BranchPickerMode::Merge { target, root },
                ..
            }) => {
                let target = target.clone();
                let root = root.clone();
                if !self.has_git_repo(&root) {
                    self.git_worktree.error =
                        Some("The active repository changed. Open Merge again.".to_owned());
                    cx.notify();
                    return;
                }
                self.dismiss_modal(window, cx);
                self.git_merge_into_branch_async(root, branch.reference(), target, window, cx);
            }
            Some(ActiveModal::BranchSwitcher {
                mode: BranchPickerMode::CreateFrom,
                repo_root,
                ..
            }) => {
                let repo_root = repo_root.clone();
                self.open_create_branch(repo_root, Some(branch.reference()), window, cx);
            }
            Some(ActiveModal::BranchSwitcher { repo_root, .. }) => {
                let repo_root = repo_root.clone();
                self.checkout_branch_from_picker(repo_root, branch, window, cx);
            }
            _ => {}
        }
    }

    fn checkout_branch_from_picker(
        &mut self,
        repo_root: PathBuf,
        branch: BranchInfo,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.git_worktree.root.is_some() {
            return;
        }
        let branch = if branch.is_remote {
            self.git_branches_for_root(&repo_root)
                .iter()
                .find(|local| !local.is_remote && local.upstream.as_deref() == Some(&branch.name))
                .cloned()
                .unwrap_or(branch)
        } else {
            branch
        };
        if branch.is_current {
            self.dismiss_modal(window, cx);
            return;
        }

        let message = format!("Switched to branch “{}”", branch.name);
        self.run_branch_checkout(repo_root, message, window, cx, move |repo| {
            if branch.is_remote {
                repo.switch_remote_branch(&branch.reference())
            } else {
                repo.switch_branch(&branch.name)
            }
        });
    }

    pub(crate) fn open_create_branch(
        &mut self,
        repo_root: PathBuf,
        start_point: Option<String>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if !self.has_git_repo(&repo_root) || self.git_worktree.root.is_some() {
            return;
        }
        self.git_worktree.error = None;
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Branch name"));
        let subscription = cx.subscribe_in(
            &input,
            window,
            |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    this.git_worktree.error = None;
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => this.submit_create_branch(window, cx),
                InputEvent::Focus | InputEvent::Blur => {}
            },
        );

        self.cancel_theme_preview(window, cx);
        input.update(cx, |state, cx| state.focus(window, cx));
        self.active_modal = Some(ActiveModal::CreateBranch(BranchCreation {
            input,
            start_point,
            repo_root,
            _subscription: subscription,
        }));
        cx.notify();
    }

    fn submit_create_branch(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(ActiveModal::CreateBranch(form)) = &self.active_modal else {
            return;
        };
        let branch = form.input.read(cx).value().trim().to_owned();
        if branch.is_empty() {
            return;
        }
        let base = form.start_point.clone();
        let repo_root = form.repo_root.clone();
        let message = format!("Created and switched to “{branch}”");
        self.run_branch_checkout(repo_root, message, window, cx, move |repo| {
            repo.create_and_switch_branch_from(&branch, base.as_deref())
        });
    }

    pub(crate) fn branch_modal_id(&self) -> Option<gpui_kit::EntityId> {
        match &self.active_modal {
            Some(ActiveModal::BranchSwitcher { input, .. }) => Some(input.entity_id()),
            Some(ActiveModal::CreateBranch(form)) => Some(form.input.entity_id()),
            _ => None,
        }
    }

    fn render_branch_checkout_notice(&self, cx: &Context<'_, Self>) -> Option<Div> {
        let theme = cx.theme();
        let (notice, color) = if let Some(error) = &self.git_worktree.error {
            (error.clone(), theme.danger)
        } else if self.git_worktree.root.is_some() {
            ("Switching branches…".to_owned(), theme.muted_foreground)
        } else {
            return None;
        };
        Some(div().text_xs().text_color(color).child(notice))
    }

    pub(super) fn render_branch_switcher_card(
        &self,
        input: &Entity<InputState>,
        selected_index: usize,
        scroll: &ScrollHandle,
        mode: &BranchPickerMode,
        repo_root: &Path,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let switching = matches!(mode, BranchPickerMode::Switch);
        let sub_suffix = self
            .branch_modal_repo_label(repo_root)
            .map_or_default(|rel| format!(" · {rel}"));
        let title = match mode {
            BranchPickerMode::Switch => format!("Git branches{sub_suffix}"),
            BranchPickerMode::Merge { target, .. } => {
                format!("Choose a branch to merge into {target}{sub_suffix}")
            }
            BranchPickerMode::CreateFrom => {
                format!("Choose a starting branch for the new branch{sub_suffix}")
            }
        };
        let query = input.read(cx).value();
        let branches: Vec<_> = self.filtered_branches(&query).collect();
        let selected = selected_index.min(branches.len().saturating_sub(1));
        let has_repo = self.has_git_repo(repo_root);
        let root_for_new = repo_root.to_path_buf();
        let mut list = div()
            .id("branch-switcher-results")
            .track_scroll(scroll)
            .flex()
            .flex_col()
            .max_h(px(360.0))
            .overflow_y_scroll()
            .gap_1();

        if branches.is_empty() {
            let message = if !has_repo {
                "No active Git repository."
            } else if query.trim().is_empty() {
                "No branches yet."
            } else {
                "No matching branches."
            };
            list = list.child(
                div()
                    .p_3()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(message),
            );
        } else {
            for (index, branch) in branches.into_iter().enumerate() {
                list = list.child(Self::render_branch_row(
                    index,
                    repo_root,
                    branch,
                    index == selected,
                    switching,
                    cx,
                ));
            }
        }

        branch_card("branch-switcher-card", cx)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .truncate()
                            .child(title),
                    )
                    .when(switching, |header| {
                        header.child(
                            Button::new("new-branch")
                                .small()
                                .secondary()
                                .label("New branch…")
                                .disabled(!has_repo)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.open_create_branch(root_for_new.clone(), None, window, cx);
                                })),
                        )
                    }),
            )
            .child(Input::new(input).disabled(self.git_worktree.root.is_some()))
            .children(self.render_branch_checkout_notice(cx))
            .child(list)
    }

    pub(super) fn render_create_branch_card(
        &self,
        form: &BranchCreation,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let sub_suffix = self
            .branch_modal_repo_label(&form.repo_root)
            .map_or_default(|rel| format!(" · {rel}"));
        let (label, source) = form.start_point.as_deref().map_or_else(
            || (format!("New branch{sub_suffix}"), "Current HEAD"),
            |base| {
                (
                    format!("Create branch from…{sub_suffix}"),
                    base.strip_prefix("refs/heads/")
                        .or_else(|| base.strip_prefix("refs/remotes/"))
                        .unwrap_or(base),
                )
            },
        );
        branch_card("git-create-branch-card", cx)
            .child(
                div()
                    .text_sm()
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .child(label),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .truncate()
                    .child(format!("Starting point · {source}")),
            )
            .child(Input::new(&form.input).disabled(self.git_worktree.root.is_some()))
            .children(self.render_branch_checkout_notice(cx))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("cancel-create-branch")
                            .small()
                            .ghost()
                            .label("Cancel")
                            .on_click(
                                cx.listener(|this, _, window, cx| this.dismiss_modal(window, cx)),
                            ),
                    )
                    .child(
                        Button::new("create-branch")
                            .small()
                            .primary()
                            .label("Create and switch")
                            .loading(self.git_worktree.root.is_some())
                            .disabled(
                                self.git_worktree.root.is_some()
                                    || form.input.read(cx).value().trim().is_empty(),
                            )
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.submit_create_branch(window, cx);
                            })),
                    ),
            )
    }

    fn render_branch_row(
        index: usize,
        repo_root: &Path,
        branch: &BranchInfo,
        selected: bool,
        switching: bool,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let selected_surface = theme.sidebar_accent;
        let checkout = branch.clone();
        let source = branch.reference();
        let root_for_create = repo_root.to_path_buf();
        let tracking = branch_tracking_label(branch);
        let tracking_color = if branch.behind > 0 {
            theme.primary
        } else {
            theme.muted_foreground
        };

        div()
            .id(("branch-row", index))
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .py_1()
            .rounded_md()
            .flex_shrink_0()
            .when(selected, |row| row.bg(selected_surface))
            .hover(move |row| row.bg(selected_surface))
            .child(
                div()
                    .id(("branch-checkout", index))
                    .flex()
                    .flex_1()
                    .min_w(px(0.0))
                    .flex_col()
                    .justify_center()
                    .gap_0p5()
                    .overflow_hidden()
                    .cursor_pointer()
                    .rounded_sm()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.choose_branch_from_picker(checkout.clone(), window, cx);
                    }))
                    .child(Self::render_branch_row_title(
                        branch,
                        tracking,
                        tracking_color,
                        cx,
                    ))
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .min_w(px(0.0))
                            .w_full()
                            .truncate()
                            .child(branch.last_commit_subject.clone()),
                    ),
            )
            .when(switching, |row| {
                row.child(
                    Button::new(("branch-create-from", index))
                        .xsmall()
                        .ghost()
                        .label("+")
                        .tooltip("Create branch from this branch")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_create_branch(
                                root_for_create.clone(),
                                Some(source.clone()),
                                window,
                                cx,
                            );
                        })),
                )
                .child(
                    div()
                        .w(px(28.0))
                        .flex_shrink_0()
                        .when(!branch.is_current, |slot| {
                            slot.child(Self::branch_actions(index, repo_root, branch, cx))
                        }),
                )
            })
    }

    fn render_branch_row_title(
        branch: &BranchInfo,
        tracking: String,
        tracking_color: gpui_kit::Hsla,
        cx: &Context<'_, Self>,
    ) -> Div {
        div()
            .flex()
            .items_center()
            .gap_2()
            .min_w(px(0.0))
            .overflow_hidden()
            .child(
                div()
                    .text_sm()
                    .min_w(px(0.0))
                    .flex_1()
                    .truncate()
                    .child(branch.name.clone()),
            )
            .when(branch.is_current, |title| {
                title.child(
                    div()
                        .flex_shrink_0()
                        .text_xs()
                        .text_color(cx.theme().success)
                        .child("Current"),
                )
            })
            .child(
                div()
                    .flex_shrink_0()
                    .max_w(px(180.0))
                    .min_w(px(0.0))
                    .text_xs()
                    .text_color(tracking_color)
                    .truncate()
                    .child(tracking),
            )
    }

    fn branch_actions(
        index: usize,
        repo_root: &Path,
        branch: &BranchInfo,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let workspace = cx.weak_entity();
        let reference = branch.reference();
        let delete_local = (!branch.is_remote).then(|| branch.name.clone());
        let delete_remote = branch.is_remote.then(|| branch.name.clone());
        let root_base = repo_root.to_path_buf();

        Button::new(("branch-actions", index))
            .xsmall()
            .ghost()
            .label("···")
            .tooltip("Branch actions")
            .dropdown_menu(move |menu, _, _| {
                let merge_workspace = workspace.clone();
                let merge_ref = reference.clone();
                let merge_root = root_base.clone();
                let rebase_workspace = workspace.clone();
                let rebase_ref = reference.clone();
                let rebase_root = root_base.clone();
                let mut menu = menu
                    .item(PopupMenuItem::new("Merge into current branch").on_click(
                        move |_, window, cx| {
                            let _ = merge_workspace.update(cx, |ws, cx| {
                                ws.dismiss_modal(window, cx);
                                ws.git_merge_branch_async(
                                    merge_root.clone(),
                                    merge_ref.clone(),
                                    window,
                                    cx,
                                );
                            });
                        },
                    ))
                    .item(
                        PopupMenuItem::new("Rebase current branch onto this branch").on_click(
                            move |_, window, cx| {
                                let _ = rebase_workspace.update(cx, |ws, cx| {
                                    ws.dismiss_modal(window, cx);
                                    ws.git_rebase_onto_async(
                                        rebase_root.clone(),
                                        rebase_ref.clone(),
                                        window,
                                        cx,
                                    );
                                });
                            },
                        ),
                    );
                if let Some(name) = &delete_local {
                    let delete_workspace = workspace.clone();
                    let delete_root = root_base.clone();
                    let name = name.clone();
                    menu = menu.item(PopupMenuItem::new("Delete local branch").on_click(
                        move |_, window, cx| {
                            let _ = delete_workspace.update(cx, |ws, cx| {
                                ws.dismiss_modal(window, cx);
                                ws.git_delete_branch_async(
                                    delete_root.clone(),
                                    name.clone(),
                                    window,
                                    cx,
                                );
                            });
                        },
                    ));
                }
                if let Some(name) = &delete_remote {
                    let delete_workspace = workspace.clone();
                    let delete_root = root_base.clone();
                    let name = name.clone();
                    menu = menu.item(PopupMenuItem::new("Delete remote branch").on_click(
                        move |_, window, cx| {
                            let _ = delete_workspace.update(cx, |ws, cx| {
                                ws.dismiss_modal(window, cx);
                                ws.git_delete_remote_branch_async(
                                    delete_root.clone(),
                                    name.clone(),
                                    window,
                                    cx,
                                );
                            });
                        },
                    ));
                }
                menu
            })
    }
}

/// Compact tracking / remote label shown beside the branch name.
fn branch_tracking_label(branch: &BranchInfo) -> String {
    branch.upstream.as_ref().map_or_else(
        || {
            if branch.is_remote {
                String::from("Remote")
            } else {
                String::from("No upstream")
            }
        },
        |upstream| match (branch.upstream_gone, branch.ahead, branch.behind) {
            (true, _, _) => format!("{upstream} · gone"),
            (false, 0, 0) => format!("{upstream} · synced"),
            (false, 0, behind) => format!("{upstream} · ↓{behind}"),
            (false, ahead, 0) => format!("{upstream} · ↑{ahead}"),
            (false, ahead, behind) => format!("{upstream} · ↑{ahead} ↓{behind}"),
        },
    )
}

fn branch_card(id: &'static str, cx: &Context<'_, CresoWorkspace>) -> gpui_kit::Stateful<Div> {
    let theme = cx.theme();
    div()
        .id(id)
        .flex()
        .flex_col()
        .w_full()
        .max_w(px(680.0))
        .mx_4()
        .gap_3()
        .p_3()
        .rounded_lg()
        .bg(theme.popover)
        .text_color(theme.popover_foreground)
        .border_1()
        .border_color(theme.border)
        .on_click(|_, _, cx| cx.stop_propagation())
}

#[cfg(test)]
mod tests {
    use creso_git::BranchInfo;

    use super::branch_tracking_label;

    fn branch(
        upstream: Option<&str>,
        upstream_gone: bool,
        ahead: u32,
        behind: u32,
        is_remote: bool,
    ) -> BranchInfo {
        BranchInfo {
            name: String::from("feature"),
            is_current: false,
            is_remote,
            upstream: upstream.map(str::to_owned),
            upstream_gone,
            ahead,
            behind,
            last_commit_subject: String::from("subject"),
        }
    }

    #[test]
    fn tracking_label_for_synced_upstream() {
        assert_eq!(
            branch_tracking_label(&branch(Some("origin/main"), false, 0, 0, false)),
            "origin/main · synced"
        );
    }

    #[test]
    fn tracking_label_for_ahead_behind_and_gone() {
        assert_eq!(
            branch_tracking_label(&branch(Some("origin/main"), false, 2, 3, false)),
            "origin/main · ↑2 ↓3"
        );
        assert_eq!(
            branch_tracking_label(&branch(Some("origin/main"), true, 1, 0, false)),
            "origin/main · gone"
        );
    }

    #[test]
    fn tracking_label_without_upstream() {
        assert_eq!(
            branch_tracking_label(&branch(None, false, 0, 0, false)),
            "No upstream"
        );
        assert_eq!(
            branch_tracking_label(&branch(None, false, 0, 0, true)),
            "Remote"
        );
    }
}
