//! Change list of the Git panel: conflicted, staged, unstaged, and untracked groups plus the
//! submodule group. Rows, stashes, and confirmation prompts live in the child modules.

use crate::git_panel::host::GitPanelAction;

mod prompts;
mod rows;
mod stashes;

use std::path::Path;

use creso_git::StatusEntry;
use creso_kit::component::ActiveTheme;
use creso_kit::{
    App, Div, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    div, px,
};

use self::rows::ChangeRowIds;
use super::ChangeBucket;
use super::model::GitRepoModel;
use super::submodules::{
    SubmoduleGroupItem, root_submodule_group_items, scoped_row_id, status_submodule_group_items,
};
use super::view::GitPanelCx;

impl GitPanelCx<'_> {
    pub(super) fn render_git_changes_scroll(
        &self,
        view: &GitRepoModel,
        multi_repo: bool,
        cx: &App,
    ) -> Div {
        let muted_color = cx.theme().muted_foreground;
        let summary = &*view.summary;

        let submodule_items = if view.is_submodule {
            status_submodule_group_items(summary)
        } else {
            root_submodule_group_items(&self.model.submodule_paths, summary)
        };

        let mut content = div().flex().flex_col().gap_3();

        if summary.total_changes() == 0 {
            content = content.child(
                div()
                    .px_2()
                    .py_2()
                    .text_xs()
                    .text_color(muted_color)
                    .child(tr!("git.changes.working_tree_clean")),
            );
        } else {
            let conflicted: Vec<&StatusEntry> = summary.conflicted.iter().collect();
            let staged: Vec<&StatusEntry> = summary.staged.iter().collect();
            let unstaged = non_submodule_entries(&summary.unstaged);
            let untracked = non_submodule_entries(&summary.untracked);

            if !conflicted.is_empty() {
                content = content.child(self.render_change_group(
                    view,
                    tr!("git.changes.conflicts"),
                    ChangeBucket::Conflicted,
                    &conflicted,
                    cx,
                ));
            }
            if !staged.is_empty() {
                content = content.child(self.render_change_group(
                    view,
                    tr!("git.changes.staged_changes"),
                    ChangeBucket::Staged,
                    &staged,
                    cx,
                ));
            }
            if !unstaged.is_empty() {
                content = content.child(self.render_change_group(
                    view,
                    tr!("git.changes.changes"),
                    ChangeBucket::Unstaged,
                    &unstaged,
                    cx,
                ));
            }
            if !untracked.is_empty() {
                content = content.child(self.render_change_group(
                    view,
                    tr!("git.changes.untracked"),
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
        view: &GitRepoModel,
        entries: &[SubmoduleGroupItem],
        cx: &App,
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
                .on_click(self.listener(move |this, _, window, cx| {
                    this.dispatch(
                        GitPanelAction::ToggleGitSubmodulesCollapsed(&root_toggle),
                        window,
                        cx,
                    );
                }))
                .child(tr!(
                    "git.changes.submodules",
                    chevron,
                    count = entries.len()
                )),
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
        view: &GitRepoModel,
        index: usize,
        rel_path: &str,
        cx: &App,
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
            .on_click(self.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.dispatch(
                    GitPanelAction::OpenGitFileInEditor(&root_click, &rel_click),
                    window,
                    cx,
                );
            }))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1p5()
                    .overflow_hidden()
                    .child(div().text_xs().text_color(muted_text).child("·"))
                    .child(self.model.icons.folder(Path::new(rel_path), false, 16., cx))
                    .child(
                        div()
                            .text_xs()
                            .child(self.model.file_display.format_path(rel_path).to_owned()),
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
                        .on_click(self.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.dispatch(
                                GitPanelAction::OpenGitFileInEditor(&root_open, &rel_open),
                                window,
                                cx,
                            );
                        }))
                        .child(tr!("git.shared.open")),
                ),
            )
    }

    fn render_change_group(
        &self,
        view: &GitRepoModel,
        title: &str,
        bucket: ChangeBucket,
        entries: &[&StatusEntry],
        cx: &App,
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
                        .on_click(self.listener(move |this, _, window, cx| {
                            this.dispatch(
                                GitPanelAction::UnstageAll(repo_root.clone()),
                                window,
                                cx,
                            );
                        }))
                        .child("−"),
                );
            }
            ChangeBucket::Unstaged | ChangeBucket::Untracked => {
                let summary = view.summary.clone();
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
                        .on_click(self.listener(move |this, _, window, cx| {
                            let paths = bucket.stage_paths(&summary);
                            this.dispatch(
                                GitPanelAction::StagePaths(repo_root.clone(), paths),
                                window,
                                cx,
                            );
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

#[cfg(test)]
mod tests {
    use creso_git::{FileChangeKind, StatusEntry};

    use super::non_submodule_entries;

    fn entry(path: &str, is_submodule: bool) -> StatusEntry {
        StatusEntry {
            path: path.to_owned(),
            original_path: None,
            kind: FileChangeKind::Modified,
            is_submodule,
        }
    }

    #[test]
    fn submodule_entries_are_left_to_the_submodule_group() {
        let entries = [
            entry("src/a.rs", false),
            entry("vendor/lib", true),
            entry("b", false),
        ];
        let paths: Vec<&str> = non_submodule_entries(&entries)
            .into_iter()
            .map(|entry| entry.path.as_str())
            .collect();
        assert_eq!(paths, ["src/a.rs", "b"]);
    }
}
