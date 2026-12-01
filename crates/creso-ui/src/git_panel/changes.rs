use super::{ChangeBucket, GitChangeKey, PendingDiscard};
use crate::workspace::CresoWorkspace;
use creso_git::{FileChangeKind, RepoSummary, StatusEntry};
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
    const fn for_bucket(bucket: ChangeBucket) -> Self {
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
    pub(super) fn render_git_stash_list(&self, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let fg = theme.foreground;
        let hover = theme.sidebar_accent;
        let border = theme.border;
        let collapsed = self.git_panel_collapse.stashes_collapsed;
        let chevron = if collapsed { "▸" } else { "▾" };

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
                    .id("git-stashes-toggle")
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
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.git_panel_collapse.stashes_collapsed =
                            !this.git_panel_collapse.stashes_collapsed;
                        cx.notify();
                    }))
                    .child(format!("{chevron} STASHES ({})", self.git_stashes.len())),
            );

        if collapsed {
            return group;
        }

        let mut list = div()
            .id("git-stashes-scroll")
            .flex()
            .flex_col()
            .max_h(px(160.0))
            .overflow_y_scroll()
            .gap_0p5();

        for entry in &self.git_stashes {
            list = list.child(Self::render_git_stash_row(entry, cx));
        }

        group = group.child(list);
        group
    }

    fn render_git_stash_row(
        entry: &creso_git::StashEntry,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let fg = theme.foreground;
        let hover = theme.sidebar_accent;
        let index = entry.index;
        let message = entry.message.clone();
        let drop_entry = entry.clone();

        div()
            .id(("git-stash-row", index as usize))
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
                            .id(("git-stash-apply", index as usize))
                            .px_1()
                            .text_xs()
                            .text_color(muted)
                            .cursor_pointer()
                            .hover(move |s| s.text_color(fg))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.git_stash_apply_async(index, window, cx);
                            }))
                            .child("Apply"),
                    )
                    .child(
                        div()
                            .id(("git-stash-drop", index as usize))
                            .px_1()
                            .text_xs()
                            .text_color(muted)
                            .cursor_pointer()
                            .hover(move |s| s.text_color(fg))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.confirm_git_stash_drop(drop_entry.clone(), window, cx);
                            }))
                            .child("Drop"),
                    ),
            )
    }

    pub(super) fn render_conflict_review(
        &self,
        summary: &RepoSummary,
        cx: &Context<'_, Self>,
    ) -> Option<Div> {
        let next = summary.conflicted.first()?.path.clone();
        let count = summary.conflicted.len();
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
                    Button::new("git-review-conflict")
                        .xsmall()
                        .primary()
                        .label("Review next conflict")
                        .disabled(self.git_worktree.root.is_some())
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.git_open_conflict_async(next.clone(), window, cx);
                        })),
                ),
        )
    }

    pub(super) fn render_discard_confirm(&self, cx: &Context<'_, Self>) -> Option<Div> {
        let pending = self.pending_discard.as_ref()?;
        let theme = cx.theme();
        let panel_surface = theme.secondary;
        let danger_surface = theme.danger;
        let danger_text = theme.danger_foreground;
        let body_text = theme.foreground;
        let muted_text = theme.muted_foreground;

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
                                .id("git-confirm-discard")
                                .px_2()
                                .py_0p5()
                                .rounded_sm()
                                .bg(danger_surface)
                                .text_xs()
                                .text_color(danger_text)
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.confirm_git_discard(window, cx);
                                }))
                                .child("Confirm"),
                        )
                        .child(
                            div()
                                .id("git-cancel-discard")
                                .px_2()
                                .py_0p5()
                                .rounded_sm()
                                .text_xs()
                                .text_color(muted_text)
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.pending_discard = None;
                                    cx.notify();
                                }))
                                .child("Cancel"),
                        ),
                ),
        )
    }

    pub(super) fn render_git_changes_scroll(
        &self,
        summary: &RepoSummary,
        cx: &Context<'_, Self>,
    ) -> Div {
        let muted_color = cx.theme().muted_foreground;

        let mut inner = div()
            .id("git-changes-scroll")
            .flex()
            .flex_col()
            .size_full()
            .overflow_y_scroll()
            .gap_3();

        if summary.total_changes() == 0 {
            inner = inner.child(
                div()
                    .px_2()
                    .py_2()
                    .text_xs()
                    .text_color(muted_color)
                    .child("Working tree clean"),
            );
        } else {
            let conflicted = non_submodule_entries(&summary.conflicted);
            let staged = non_submodule_entries(&summary.staged);
            let unstaged = non_submodule_entries(&summary.unstaged);
            let untracked = non_submodule_entries(&summary.untracked);
            let submodules = submodule_entries(summary);

            if !conflicted.is_empty() {
                inner = inner.child(self.render_change_group(
                    "CONFLICTS",
                    ChangeBucket::Conflicted,
                    &conflicted,
                    cx,
                ));
            }
            if !staged.is_empty() {
                inner = inner.child(self.render_change_group(
                    "STAGED CHANGES",
                    ChangeBucket::Staged,
                    &staged,
                    cx,
                ));
            }
            if !unstaged.is_empty() {
                inner = inner.child(self.render_change_group(
                    "CHANGES",
                    ChangeBucket::Unstaged,
                    &unstaged,
                    cx,
                ));
            }
            if !untracked.is_empty() {
                inner = inner.child(self.render_change_group(
                    "UNTRACKED",
                    ChangeBucket::Untracked,
                    &untracked,
                    cx,
                ));
            }
            if !submodules.is_empty() {
                inner = inner.child(self.render_submodule_group(&submodules, cx));
            }
        }

        div().flex_1().min_h(px(0.0)).w_full().child(inner)
    }

    fn render_submodule_group(
        &self,
        entries: &[(ChangeBucket, &StatusEntry)],
        cx: &Context<'_, Self>,
    ) -> Div {
        let theme = cx.theme();
        let muted_color = theme.muted_foreground;
        let fg = theme.foreground;
        let hover = theme.sidebar_accent;
        let collapsed = self.git_panel_collapse.submodules_collapsed;
        let chevron = if collapsed { "▸" } else { "▾" };

        let mut group = div().flex().flex_col().gap_0p5().child(
            div()
                .id("git-submodules-toggle")
                .px_2()
                .py_0p5()
                .rounded_sm()
                .cursor_pointer()
                .text_xs()
                .text_color(muted_color)
                .hover(move |s| s.bg(hover).text_color(fg))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.git_panel_collapse.submodules_collapsed =
                        !this.git_panel_collapse.submodules_collapsed;
                    cx.notify();
                }))
                .child(format!("{chevron} SUBMODULES ({})", entries.len())),
        );

        if collapsed {
            return group;
        }

        for (idx, (bucket, entry)) in entries.iter().enumerate() {
            group = group.child(self.render_git_entry_row(*bucket, idx, entry, cx));
        }
        group
    }

    fn render_change_group(
        &self,
        title: &str,
        bucket: ChangeBucket,
        entries: &[&StatusEntry],
        cx: &Context<'_, Self>,
    ) -> Div {
        let theme = cx.theme();
        let muted_color = theme.muted_foreground;
        let default_text = theme.foreground;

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
                        .id("git-unstage-all")
                        .px_1()
                        .rounded_sm()
                        .text_xs()
                        .text_color(muted_color)
                        .cursor_pointer()
                        .hover(move |s| s.text_color(default_text))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.git_unstage_all_async(window, cx);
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
                        .id(button_id)
                        .px_1()
                        .rounded_sm()
                        .text_xs()
                        .text_color(muted_color)
                        .cursor_pointer()
                        .hover(move |s| s.text_color(default_text))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.git_stage_all_async(window, cx);
                        }))
                        .child("+"),
                );
            }
            ChangeBucket::Conflicted => {}
        }

        let mut group = div().flex().flex_col().gap_0p5().child(header);

        for (idx, entry) in entries.iter().enumerate() {
            group = group.child(self.render_git_entry_row(bucket, idx, entry, cx));
        }

        group
    }
}

fn non_submodule_entries(entries: &[StatusEntry]) -> Vec<&StatusEntry> {
    entries.iter().filter(|entry| !entry.is_submodule).collect()
}

fn submodule_entries(summary: &RepoSummary) -> Vec<(ChangeBucket, &StatusEntry)> {
    let mut entries = Vec::new();
    for entry in &summary.conflicted {
        if entry.is_submodule {
            entries.push((ChangeBucket::Conflicted, entry));
        }
    }
    for entry in &summary.staged {
        if entry.is_submodule {
            entries.push((ChangeBucket::Staged, entry));
        }
    }
    for entry in &summary.unstaged {
        if entry.is_submodule {
            entries.push((ChangeBucket::Unstaged, entry));
        }
    }
    for entry in &summary.untracked {
        if entry.is_submodule {
            entries.push((ChangeBucket::Untracked, entry));
        }
    }
    entries
}

impl CresoWorkspace {
    fn render_git_entry_controls(
        ids: ChangeRowIds,
        index: usize,
        key: &GitChangeKey,
        cx: &Context<'_, Self>,
    ) -> Div {
        let theme = cx.theme();
        let default_text = theme.foreground;
        let muted_text = theme.muted_foreground;
        let danger_text = theme.danger;

        let is_staged = key.bucket == ChangeBucket::Staged;
        let is_untracked = key.bucket == ChangeBucket::Untracked;
        let rel_stage_toggle = key.path.clone();
        let rel_discard = key.path.clone();
        let rel_open = key.path.clone();

        let mut controls = div().flex().flex_row().items_center().gap_1().child(
            div()
                .id((ids.toggle, index))
                .px_1()
                .rounded_sm()
                .text_xs()
                .text_color(muted_text)
                .hover(move |s| s.text_color(default_text))
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    if is_staged {
                        this.git_unstage_file_async(rel_stage_toggle.clone(), window, cx);
                    } else {
                        this.git_stage_file_async(rel_stage_toggle.clone(), window, cx);
                    }
                }))
                .child(if is_staged { "−" } else { "+" }),
        );

        if !is_staged {
            controls = controls.child(
                div()
                    .id((ids.discard, index))
                    .px_1()
                    .rounded_sm()
                    .text_xs()
                    .text_color(muted_text)
                    .hover(move |s| s.text_color(danger_text))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.pending_discard =
                            Some(PendingDiscard::single(rel_discard.clone(), is_untracked));
                        cx.notify();
                    }))
                    .child("↶"),
            );
        }

        controls.child(
            div()
                .id((ids.open, index))
                .px_1()
                .rounded_sm()
                .text_xs()
                .text_color(muted_text)
                .hover(move |s| s.text_color(default_text))
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.open_git_file_in_editor(&rel_open, window, cx);
                }))
                .child("Open"),
        )
    }

    fn render_git_entry_row(
        &self,
        bucket: ChangeBucket,
        index: usize,
        entry: &StatusEntry,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let sidebar_surface = theme.sidebar;
        let selected_surface = theme.sidebar_accent;
        let default_text = theme.foreground;
        let is_staged = bucket == ChangeBucket::Staged;
        let is_untracked = bucket == ChangeBucket::Untracked;
        let is_conflict = bucket == ChangeBucket::Conflicted;
        let key = GitChangeKey {
            path: entry.path.clone(),
            bucket,
        };
        let is_selected = self.git_selected.contains(&key);
        let is_active_diff = self.active_diff.as_ref().is_some_and(|diff| {
            diff.commit_rev.is_none()
                && diff.rel_path == entry.path
                && diff.is_conflict == is_conflict
                && (is_conflict || (diff.staged == is_staged && diff.untracked == is_untracked))
        });

        let ids = ChangeRowIds::for_bucket(bucket);

        let controls = if is_conflict {
            Self::render_conflict_entry_controls(index, &entry.path, cx)
        } else {
            Self::render_git_entry_controls(ids, index, &key, cx)
        };

        let key_click = key.clone();

        div()
            .id((ids.row, index))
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
                    this.open_git_changes_context_menu(&key, event.position, window, cx);
                }),
            )
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                this.handle_git_entry_click(key_click.clone(), event, window, cx);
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
            .child(self.file_icon(
                Some(entry.path.as_ref()),
                creso_core::LanguageId::from_path(entry.path.as_ref()),
                16.,
                cx,
            ))
            .child(
                div()
                    .text_xs()
                    .child(self.config.file_display.format_path(&entry.path).to_owned()),
            )
    }

    fn render_conflict_entry_controls(index: usize, rel_path: &str, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let muted_text = theme.muted_foreground;
        let default_text = theme.foreground;
        let danger_text = theme.danger;

        let rel_ours = rel_path.to_owned();
        let rel_theirs = rel_path.to_owned();
        let rel_open = rel_path.to_owned();

        div()
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .child(
                div()
                    .id(("git-conflict-ours", index))
                    .px_1()
                    .rounded_sm()
                    .text_xs()
                    .text_color(muted_text)
                    .hover(move |s| s.text_color(default_text))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.git_checkout_ours_async(rel_ours.clone(), window, cx);
                    }))
                    .child("Ours"),
            )
            .child(
                div()
                    .id(("git-conflict-theirs", index))
                    .px_1()
                    .rounded_sm()
                    .text_xs()
                    .text_color(muted_text)
                    .hover(move |s| s.text_color(default_text))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.git_checkout_theirs_async(rel_theirs.clone(), window, cx);
                    }))
                    .child("Theirs"),
            )
            .child(
                div()
                    .id(("git-conflict-open", index))
                    .px_1()
                    .rounded_sm()
                    .text_xs()
                    .text_color(muted_text)
                    .hover(move |s| s.text_color(danger_text))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.open_git_file_in_editor(&rel_open, window, cx);
                    }))
                    .child("Open"),
            )
    }
}
