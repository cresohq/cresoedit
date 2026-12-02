use std::path::Path;

use super::submodules::{
    GitRepoView, SubmoduleGroupItem, root_submodule_group_items, scoped_row_id,
    status_submodule_group_items,
};
use super::{ChangeBucket, GitChangeKey};
use crate::workspace::CresoWorkspace;
use creso_git::{FileChangeKind, StatusEntry};
use gpui_kit::component::{
    ActiveTheme, Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
};
use gpui_kit::{
    ClickEvent, Context, Div, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    ParentElement, StatefulInteractiveElement, Styled, div, px,
};

#[derive(Clone, Copy)]
struct ChangeRowIds {
    row: &'static str,
    toggle: &'static str,
    discard: &'static str,
    open: &'static str,
}

impl ChangeRowIds {
    const fn for_bucket(bucket: ChangeBucket, is_submodule_group: bool) -> Self {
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

impl CresoWorkspace {
    pub(super) fn render_git_stash_list(view: &GitRepoView<'_>, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let fg = theme.foreground;
        let hover = theme.sidebar_accent;
        let border = theme.border;
        let collapsed = view.collapse.stashes_collapsed;
        let chevron = if collapsed { "▸" } else { "▾" };
        let slot = view.ui_slot;
        let repo_root = view.root();
        let root_toggle = repo_root.clone();

        let mut group = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap_0p5()
            .pt_1p5()
            .border_t_1()
            .border_color(border)
            .child(
                div()
                    .id(("git-stashes-toggle", slot))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .px_2()
                    .py_0p5()
                    .rounded_sm()
                    .cursor_pointer()
                    .text_xs()
                    .text_color(muted)
                    .hover(move |s| s.bg(hover).text_color(fg))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.toggle_git_stashes_collapsed(&root_toggle, cx);
                        cx.notify();
                    }))
                    .child(format!("{chevron} STASHES ({})", view.stashes.len())),
            );

        if collapsed {
            return group;
        }

        let mut list = div()
            .id(("git-stashes-scroll", slot))
            .flex()
            .flex_col()
            .max_h(px(160.0))
            .overflow_y_scroll()
            .gap_0p5();

        for entry in view.stashes {
            list = list.child(Self::render_git_stash_row(slot, &repo_root, entry, cx));
        }

        group = group.child(list);
        group
    }

    fn render_git_stash_row(
        slot: usize,
        repo_root: &Path,
        entry: &creso_git::StashEntry,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let fg = theme.foreground;
        let hover = theme.sidebar_accent;
        let index = entry.index;
        let row_id = scoped_row_id(slot, index as usize);
        let message = entry.message.clone();
        let drop_entry = entry.clone();
        let root_apply = repo_root.to_path_buf();
        let root_drop = repo_root.to_path_buf();

        div()
            .id(("git-stash-row", row_id))
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .px_2()
            .py_0p5()
            .rounded_sm()
            .hover(move |s| s.bg(hover))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .truncate()
                    .text_xs()
                    .text_color(fg)
                    .child(format!("stash@{{{index}}}: {message}")),
            )
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .flex_row()
                    .gap_1()
                    .child(
                        div()
                            .id(("git-stash-apply", row_id))
                            .px_1()
                            .text_xs()
                            .text_color(muted)
                            .cursor_pointer()
                            .hover(move |s| s.text_color(fg))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.git_stash_apply_async(root_apply.clone(), index, window, cx);
                            }))
                            .child("Apply"),
                    )
                    .child(
                        div()
                            .id(("git-stash-drop", row_id))
                            .px_1()
                            .text_xs()
                            .text_color(muted)
                            .cursor_pointer()
                            .hover(move |s| s.text_color(fg))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.confirm_git_stash_drop(
                                    root_drop.clone(),
                                    drop_entry.clone(),
                                    window,
                                    cx,
                                );
                            }))
                            .child("Drop"),
                    ),
            )
    }

    pub(super) fn render_conflict_review(
        &self,
        view: &GitRepoView<'_>,
        cx: &Context<'_, Self>,
    ) -> Option<Div> {
        let next = view.summary.conflicted.first()?.path.clone();
        let count = view.summary.conflicted.len();
        let repo_root = view.root();
        Some(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().danger)
                        .child(if count == 1 {
                            "1 unresolved file".to_owned()
                        } else {
                            format!("{count} unresolved files")
                        }),
                )
                .child(
                    Button::new(("git-review-conflict", view.ui_slot))
                        .xsmall()
                        .primary()
                        .label("Review next conflict")
                        .disabled(self.git_worktree.root.is_some())
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.git_open_conflict_async(
                                repo_root.clone(),
                                next.clone(),
                                window,
                                cx,
                            );
                        })),
                ),
        )
    }

    pub(super) fn render_discard_confirm(
        view: &GitRepoView<'_>,
        cx: &Context<'_, Self>,
    ) -> Option<Div> {
        let pending = view.pending_discard?;
        let theme = cx.theme();
        let panel_surface = theme.secondary;
        let danger_surface = theme.danger;
        let danger_text = theme.danger_foreground;
        let body_text = theme.foreground;
        let muted_text = theme.muted_foreground;
        let slot = view.ui_slot;
        let root_confirm = view.root();
        let root_cancel = view.root();

        let prompt = match pending.items.as_slice() {
            [(path, true)] => format!("Delete untracked file “{path}”?"),
            [(path, false)] => format!("Discard changes to “{path}”?"),
            items if items.iter().all(|(_, u)| *u) => {
                format!("Delete {} untracked files?", items.len())
            }
            items => format!("Discard changes in {} files?", items.len()),
        };

        Some(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .p_2()
                .rounded_md()
                .bg(panel_surface)
                .border_1()
                .border_color(danger_surface)
                .child(div().text_xs().text_color(body_text).child(prompt))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap_2()
                        .child(
                            div()
                                .id(("git-confirm-discard", slot))
                                .px_2()
                                .py_0p5()
                                .rounded_sm()
                                .bg(danger_surface)
                                .text_xs()
                                .text_color(danger_text)
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.confirm_git_discard(root_confirm.clone(), window, cx);
                                }))
                                .child("Confirm"),
                        )
                        .child(
                            div()
                                .id(("git-cancel-discard", slot))
                                .px_2()
                                .py_0p5()
                                .rounded_sm()
                                .text_xs()
                                .text_color(muted_text)
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.set_pending_discard_for_root(&root_cancel, None);
                                    cx.notify();
                                }))
                                .child("Cancel"),
                        ),
                ),
        )
    }

    pub(super) fn render_git_changes_scroll(
        &self,
        view: &GitRepoView<'_>,
        multi_repo: bool,
        cx: &Context<'_, Self>,
    ) -> Div {
        let muted_color = cx.theme().muted_foreground;
        let summary = view.summary;

        let submodule_items = if view.is_submodule {
            status_submodule_group_items(summary)
        } else {
            let discovered: Vec<String> = self
                .git_submodules
                .iter()
                .map(|sub| sub.rel_path.clone())
                .collect();
            root_submodule_group_items(&discovered, summary)
        };

        let mut content = div().flex().flex_col().gap_3();

        if summary.total_changes() == 0 {
            content = content.child(
                div()
                    .px_2()
                    .py_2()
                    .text_xs()
                    .text_color(muted_color)
                    .child("Working tree clean"),
            );
        } else {
            let conflicted: Vec<&StatusEntry> = summary.conflicted.iter().collect();
            let staged: Vec<&StatusEntry> = summary.staged.iter().collect();
            let unstaged = non_submodule_entries(&summary.unstaged);
            let untracked = non_submodule_entries(&summary.untracked);

            if !conflicted.is_empty() {
                content = content.child(self.render_change_group(
                    view,
                    "CONFLICTS",
                    ChangeBucket::Conflicted,
                    &conflicted,
                    cx,
                ));
            }
            if !staged.is_empty() {
                content = content.child(self.render_change_group(
                    view,
                    "STAGED CHANGES",
                    ChangeBucket::Staged,
                    &staged,
                    cx,
                ));
            }
            if !unstaged.is_empty() {
                content = content.child(self.render_change_group(
                    view,
                    "CHANGES",
                    ChangeBucket::Unstaged,
                    &unstaged,
                    cx,
                ));
            }
            if !untracked.is_empty() {
                content = content.child(self.render_change_group(
                    view,
                    "UNTRACKED",
                    ChangeBucket::Untracked,
                    &untracked,
                    cx,
                ));
            }
        }

        if !submodule_items.is_empty() {
            content = content.child(self.render_submodule_group(view, &submodule_items, cx));
        }

        if multi_repo {
            return content;
        }

        let inner = div()
            .id(("git-changes-scroll", view.ui_slot))
            .flex()
            .flex_col()
            .size_full()
            .overflow_y_scroll()
            .child(content);

        div().flex_1().min_h(px(0.0)).w_full().child(inner)
    }

    fn render_submodule_group(
        &self,
        view: &GitRepoView<'_>,
        entries: &[SubmoduleGroupItem],
        cx: &Context<'_, Self>,
    ) -> Div {
        let theme = cx.theme();
        let muted_color = theme.muted_foreground;
        let fg = theme.foreground;
        let hover = theme.sidebar_accent;
        let collapsed = view.collapse.submodules_collapsed;
        let chevron = if collapsed { "▸" } else { "▾" };
        let root_toggle = view.root();

        let mut group = div().flex().flex_col().gap_0p5().child(
            div()
                .id(("git-submodules-toggle", view.ui_slot))
                .px_2()
                .py_0p5()
                .rounded_sm()
                .cursor_pointer()
                .text_xs()
                .text_color(muted_color)
                .hover(move |s| s.bg(hover).text_color(fg))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.toggle_git_submodules_collapsed(&root_toggle, cx);
                    cx.notify();
                }))
                .child(format!("{chevron} SUBMODULES ({})", entries.len())),
        );

        if collapsed {
            return group;
        }

        for (idx, item) in entries.iter().enumerate() {
            group = match item {
                SubmoduleGroupItem::Changed { bucket, entry } => {
                    group.child(self.render_git_entry_row(view, *bucket, idx, entry, true, cx))
                }
                SubmoduleGroupItem::Clean { path } => {
                    group.child(self.render_clean_submodule_row(view, idx, path, cx))
                }
            };
        }
        group
    }

    fn render_clean_submodule_row(
        &self,
        view: &GitRepoView<'_>,
        index: usize,
        rel_path: &str,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let sidebar_surface = theme.sidebar;
        let selected_surface = theme.sidebar_accent;
        let default_text = theme.foreground;
        let muted_text = theme.muted_foreground;
        let repo_root = view.root();
        let row_id = scoped_row_id(view.ui_slot, index);
        let ids = ChangeRowIds::for_bucket(ChangeBucket::Unstaged, true);
        let rel_open = rel_path.to_owned();
        let root_open = repo_root.clone();
        let rel_click = rel_path.to_owned();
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
            .bg(sidebar_surface)
            .text_color(default_text)
            .hover(move |s| s.bg(selected_surface))
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.open_git_file_in_editor(&root_click, &rel_click, window, cx);
            }))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1p5()
                    .overflow_hidden()
                    .child(div().text_xs().text_color(muted_text).child("·"))
                    .child(self.folder_icon(Path::new(rel_path), false, 16., cx))
                    .child(
                        div()
                            .text_xs()
                            .child(self.config.file_display.format_path(rel_path).to_owned()),
                    ),
            )
            .child(
                div().flex().flex_row().items_center().gap_1().child(
                    div()
                        .id((ids.open, row_id))
                        .px_1()
                        .rounded_sm()
                        .text_xs()
                        .text_color(muted_text)
                        .hover(move |s| s.text_color(default_text))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.open_git_file_in_editor(&root_open, &rel_open, window, cx);
                        }))
                        .child("Open"),
                ),
            )
    }

    fn render_change_group(
        &self,
        view: &GitRepoView<'_>,
        title: &str,
        bucket: ChangeBucket,
        entries: &[&StatusEntry],
        cx: &Context<'_, Self>,
    ) -> Div {
        let theme = cx.theme();
        let muted_color = theme.muted_foreground;
        let default_text = theme.foreground;
        let slot = view.ui_slot;
        let repo_root = view.root();

        let mut header = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .px_2()
            .child(
                div()
                    .text_xs()
                    .text_color(muted_color)
                    .child(format!("{title} ({})", entries.len())),
            );

        // Bulk stage/unstage sits on the same row as the section title (VS Code / Cursor style).
        match bucket {
            ChangeBucket::Staged => {
                header = header.child(
                    div()
                        .id(("git-unstage-all", slot))
                        .px_1()
                        .rounded_sm()
                        .text_xs()
                        .text_color(muted_color)
                        .cursor_pointer()
                        .hover(move |s| s.text_color(default_text))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.git_unstage_all_async(repo_root.clone(), window, cx);
                        }))
                        .child("−"),
                );
            }
            ChangeBucket::Unstaged | ChangeBucket::Untracked => {
                let button_id = if bucket == ChangeBucket::Unstaged {
                    "git-stage-all-changes"
                } else {
                    "git-stage-all-untracked"
                };
                header = header.child(
                    div()
                        .id((button_id, slot))
                        .px_1()
                        .rounded_sm()
                        .text_xs()
                        .text_color(muted_color)
                        .cursor_pointer()
                        .hover(move |s| s.text_color(default_text))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.git_stage_all_async(repo_root.clone(), window, cx);
                        }))
                        .child("+"),
                );
            }
            ChangeBucket::Conflicted => {}
        }

        let mut group = div().flex().flex_col().gap_0p5().child(header);

        for (idx, entry) in entries.iter().enumerate() {
            group = group.child(self.render_git_entry_row(view, bucket, idx, entry, false, cx));
        }

        group
    }
}

fn non_submodule_entries(entries: &[StatusEntry]) -> Vec<&StatusEntry> {
    entries.iter().filter(|entry| !entry.is_submodule).collect()
}

impl CresoWorkspace {
    fn render_git_entry_controls(
        repo_root: &Path,
        ids: ChangeRowIds,
        row_id: usize,
        key: &GitChangeKey,
        cx: &Context<'_, Self>,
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
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.git_toggle_stage_row_async(
                        root_stage.clone(),
                        &key_stage_toggle,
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
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.git_request_discard_row(&root_discard, &key_discard, cx);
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
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.open_git_file_in_editor(&root_open, &rel_open, window, cx);
                }))
                .child("Open"),
        )
    }

    fn render_git_entry_row(
        &self,
        view: &GitRepoView<'_>,
        bucket: ChangeBucket,
        index: usize,
        entry: &StatusEntry,
        is_submodule_group: bool,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let sidebar_surface = theme.sidebar;
        let selected_surface = theme.sidebar_accent;
        let default_text = theme.foreground;
        let is_staged = bucket == ChangeBucket::Staged;
        let is_untracked = bucket == ChangeBucket::Untracked;
        let is_conflict = bucket == ChangeBucket::Conflicted;
        let repo_root = view.root();
        let row_id = scoped_row_id(view.ui_slot, index);
        let key = GitChangeKey {
            path: entry.path.clone(),
            bucket,
        };
        let is_selected = view.selected.contains(&key);
        let is_active_diff = self.active_diff.as_ref().is_some_and(|diff| {
            diff.repo_root == repo_root
                && diff.commit_rev.is_none()
                && diff.rel_path == entry.path
                && diff.is_conflict == is_conflict
                && (is_conflict || (diff.staged == is_staged && diff.untracked == is_untracked))
        });

        let ids = ChangeRowIds::for_bucket(bucket, is_submodule_group);

        let controls = if is_conflict {
            Self::render_conflict_entry_controls(&repo_root, row_id, &entry.path, cx)
        } else {
            Self::render_git_entry_controls(&repo_root, ids, row_id, &key, cx)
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
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.open_git_changes_context_menu(
                        &root_menu,
                        &key,
                        event.position,
                        window,
                        cx,
                    );
                }),
            )
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                this.handle_git_entry_click(
                    root_click.clone(),
                    key_click.clone(),
                    event,
                    window,
                    cx,
                );
            }))
            .child(self.render_git_entry_label(entry, cx))
            .child(controls)
    }

    fn render_git_entry_label(&self, entry: &StatusEntry, cx: &Context<'_, Self>) -> Div {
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
                self.folder_icon(entry.path.as_ref(), false, 16., cx)
            } else {
                self.file_icon(
                    Some(entry.path.as_ref()),
                    creso_core::LanguageId::from_path(entry.path.as_ref()),
                    16.,
                    cx,
                )
            })
            .child(
                div()
                    .text_xs()
                    .child(self.config.file_display.format_path(&entry.path).to_owned()),
            )
    }

    fn render_conflict_entry_controls(
        repo_root: &Path,
        row_id: usize,
        rel_path: &str,
        cx: &Context<'_, Self>,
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
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.git_checkout_ours_async(
                            root_ours.clone(),
                            rel_ours.clone(),
                            window,
                            cx,
                        );
                    }))
                    .child("Ours"),
            )
            .child(
                div()
                    .id(("git-conflict-theirs", row_id))
                    .px_1()
                    .rounded_sm()
                    .text_xs()
                    .text_color(muted_text)
                    .hover(move |s| s.text_color(default_text))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.git_checkout_theirs_async(
                            root_theirs.clone(),
                            rel_theirs.clone(),
                            window,
                            cx,
                        );
                    }))
                    .child("Theirs"),
            )
            .child(
                div()
                    .id(("git-conflict-open", row_id))
                    .px_1()
                    .rounded_sm()
                    .text_xs()
                    .text_color(muted_text)
                    .hover(move |s| s.text_color(danger_text))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.open_git_file_in_editor(&root_open, &rel_open, window, cx);
                    }))
                    .child("Open"),
            )
    }
}
