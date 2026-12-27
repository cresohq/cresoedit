//! One file row in the change list: status badge, icon, path, and its stage, discard,
//! conflict, and open controls.

use crate::git_panel::host::GitPanelAction;

use std::path::Path;

use creso_git::{FileChangeKind, StatusEntry};
use gpui_kit::component::ActiveTheme;
use gpui_kit::{
    App, ClickEvent, Div, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    ParentElement, StatefulInteractiveElement, Styled, div,
};

use crate::git_panel::model::GitRepoModel;
use crate::git_panel::submodules::scoped_row_id;
use crate::git_panel::view::GitPanelCx;
use crate::git_panel::{ChangeBucket, GitChangeKey};

/// Element ID prefixes for one row and its controls, distinct per change group.
#[derive(Clone, Copy)]
pub(super) struct ChangeRowIds {
    pub(super) row: &'static str,
    toggle: &'static str,
    discard: &'static str,
    pub(super) open: &'static str,
}

impl ChangeRowIds {
    pub(super) const fn for_bucket(bucket: ChangeBucket, is_submodule_group: bool) -> Self {
        if is_submodule_group {
            return Self {
                row: "git-sub-row",
                toggle: "git-sub-toggle",
                discard: "git-sub-discard",
                open: "git-sub-open",
            };
        }
        match bucket {
            ChangeBucket::Conflicted => Self {
                row: "git-conflicted",
                toggle: "git-conflicted-toggle",
                discard: "git-conflicted-discard",
                open: "git-conflicted-open-row",
            },
            ChangeBucket::Staged => Self {
                row: "git-staged",
                toggle: "git-staged-toggle",
                discard: "git-staged-discard",
                open: "git-staged-open",
            },
            ChangeBucket::Unstaged => Self {
                row: "git-unstaged",
                toggle: "git-unstaged-toggle",
                discard: "git-unstaged-discard",
                open: "git-unstaged-open",
            },
            ChangeBucket::Untracked => Self {
                row: "git-untracked",
                toggle: "git-untracked-toggle",
                discard: "git-untracked-discard",
                open: "git-untracked-open",
            },
        }
    }
}

impl GitPanelCx<'_> {
    fn render_git_entry_controls(
        &self,
        repo_root: &Path,
        ids: ChangeRowIds,
        row_id: usize,
        key: &GitChangeKey,
        cx: &App,
    ) -> Div {
        let theme = cx.theme();
        let default_text = theme.foreground;
        let muted_text = theme.muted_foreground;
        let danger_text = theme.danger;

        let is_staged = key.bucket == ChangeBucket::Staged;
        let key_stage_toggle = key.clone();
        let key_discard = key.clone();
        let rel_open = key.path.clone();
        let root_stage = repo_root.to_path_buf();
        let root_discard = repo_root.to_path_buf();
        let root_open = repo_root.to_path_buf();

        let mut controls = div().flex().flex_row().items_center().gap_1().child(
            div()
                .id((ids.toggle, row_id))
                .px_1()
                .rounded_sm()
                .text_xs()
                .text_color(muted_text)
                .hover(move |s| s.text_color(default_text))
                .on_click(self.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.dispatch(
                        GitPanelAction::ToggleStageRow(root_stage.clone(), &key_stage_toggle),
                        window,
                        cx,
                    );
                }))
                .child(if is_staged { "−" } else { "+" }),
        );

        if !is_staged {
            controls = controls.child(
                div()
                    .id((ids.discard, row_id))
                    .px_1()
                    .rounded_sm()
                    .text_xs()
                    .text_color(muted_text)
                    .hover(move |s| s.text_color(danger_text))
                    .on_click(self.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.dispatch(
                            GitPanelAction::RequestDiscardRow(&root_discard, &key_discard),
                            window,
                            cx,
                        );
                    }))
                    .child("↶"),
            );
        }

        controls.child(
            div()
                .id((ids.open, row_id))
                .px_1()
                .rounded_sm()
                .text_xs()
                .text_color(muted_text)
                .hover(move |s| s.text_color(default_text))
                .on_click(self.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.dispatch(
                        GitPanelAction::OpenGitFileInEditor(&root_open, &rel_open),
                        window,
                        cx,
                    );
                }))
                .child(tr!("git.shared.open")),
        )
    }

    pub(super) fn render_git_entry_row(
        &self,
        view: &GitRepoModel,
        bucket: ChangeBucket,
        index: usize,
        entry: &StatusEntry,
        is_submodule_group: bool,
        cx: &App,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let sidebar_surface = theme.sidebar;
        let selected_surface = theme.sidebar_accent;
        let default_text = theme.foreground;
        let is_conflict = bucket == ChangeBucket::Conflicted;
        let repo_root = view.root();
        let row_id = scoped_row_id(view.ui_slot, index);
        let key = GitChangeKey {
            path: entry.path.clone(),
            bucket,
        };
        let is_selected = view.selected.contains(&key);
        let is_active_diff = self.model.is_active_change(&repo_root, &entry.path, bucket);

        let ids = ChangeRowIds::for_bucket(bucket, is_submodule_group);

        let controls = if is_conflict {
            self.render_conflict_entry_controls(&repo_root, row_id, &entry.path, cx)
        } else {
            self.render_git_entry_controls(&repo_root, ids, row_id, &key, cx)
        };

        let key_click = key.clone();
        let root_menu = repo_root.clone();
        let root_click = repo_root;

        div()
            .id((ids.row, row_id))
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .px_2()
            .py_0p5()
            .rounded_sm()
            .cursor_pointer()
            .bg(if is_selected || is_active_diff {
                selected_surface
            } else {
                sidebar_surface
            })
            .text_color(default_text)
            .hover(move |s| s.bg(selected_surface))
            .on_mouse_down(
                MouseButton::Right,
                self.listener(move |this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.dispatch(
                        GitPanelAction::OpenGitChangesContextMenu(&root_menu, &key, event.position),
                        window,
                        cx,
                    );
                }),
            )
            .on_click(self.listener(move |this, event: &ClickEvent, window, cx| {
                this.dispatch(
                    GitPanelAction::HandleGitEntryClick(
                        root_click.clone(),
                        key_click.clone(),
                        event,
                    ),
                    window,
                    cx,
                );
            }))
            .child(self.render_git_entry_label(entry, cx))
            .child(controls)
    }

    fn render_git_entry_label(&self, entry: &StatusEntry, cx: &App) -> Div {
        let theme = cx.theme();
        let badge_color = match entry.kind {
            FileChangeKind::Added | FileChangeKind::Untracked => theme.success,
            FileChangeKind::Deleted | FileChangeKind::Conflicted => theme.danger,
            FileChangeKind::Modified | FileChangeKind::Renamed | FileChangeKind::Copied => {
                theme.warning
            }
        };

        div()
            .flex()
            .flex_row()
            .items_center()
            .gap_1p5()
            .overflow_hidden()
            .child(
                div()
                    .text_xs()
                    .text_color(badge_color)
                    .child(entry.kind.badge()),
            )
            .child(if entry.is_submodule {
                self.model.icons.folder(entry.path.as_ref(), false, 16., cx)
            } else {
                self.model.icons.file(
                    Some(entry.path.as_ref()),
                    creso_core::LanguageId::from_path(entry.path.as_ref()),
                    16.,
                    cx,
                )
            })
            .child(
                div()
                    .text_xs()
                    .child(self.model.file_display.format_path(&entry.path).to_owned()),
            )
    }

    fn render_conflict_entry_controls(
        &self,
        repo_root: &Path,
        row_id: usize,
        rel_path: &str,
        cx: &App,
    ) -> Div {
        let theme = cx.theme();
        let muted_text = theme.muted_foreground;
        let default_text = theme.foreground;
        let danger_text = theme.danger;

        let rel_ours = rel_path.to_owned();
        let rel_theirs = rel_path.to_owned();
        let rel_open = rel_path.to_owned();
        let root_ours = repo_root.to_path_buf();
        let root_theirs = repo_root.to_path_buf();
        let root_open = repo_root.to_path_buf();

        div()
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .child(
                div()
                    .id(("git-conflict-ours", row_id))
                    .px_1()
                    .rounded_sm()
                    .text_xs()
                    .text_color(muted_text)
                    .hover(move |s| s.text_color(default_text))
                    .on_click(self.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.dispatch(
                            GitPanelAction::CheckoutOurs(root_ours.clone(), rel_ours.clone()),
                            window,
                            cx,
                        );
                    }))
                    .child(tr!("git.shared.ours")),
            )
            .child(
                div()
                    .id(("git-conflict-theirs", row_id))
                    .px_1()
                    .rounded_sm()
                    .text_xs()
                    .text_color(muted_text)
                    .hover(move |s| s.text_color(default_text))
                    .on_click(self.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.dispatch(
                            GitPanelAction::CheckoutTheirs(root_theirs.clone(), rel_theirs.clone()),
                            window,
                            cx,
                        );
                    }))
                    .child(tr!("git.shared.theirs")),
            )
            .child(
                div()
                    .id(("git-conflict-open", row_id))
                    .px_1()
                    .rounded_sm()
                    .text_xs()
                    .text_color(muted_text)
                    .hover(move |s| s.text_color(danger_text))
                    .on_click(self.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.dispatch(
                            GitPanelAction::OpenConflict(root_open.clone(), rel_open.clone()),
                            window,
                            cx,
                        );
                    }))
                    .child(tr!("git.shared.open")),
            )
    }
}
