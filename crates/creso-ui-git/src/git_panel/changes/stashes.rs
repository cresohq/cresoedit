//! Stash list in the Git panel: collapsible group with apply and drop per stash.

use crate::git_panel::host::GitPanelAction;

use std::path::Path;

use creso_kit::component::ActiveTheme;
use creso_kit::{
    App, Div, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    div, px,
};

use crate::git_panel::model::GitRepoModel;
use crate::git_panel::submodules::scoped_row_id;
use crate::git_panel::view::GitPanelCx;

impl GitPanelCx<'_> {
    pub(in crate::git_panel) fn render_git_stash_list(&self, view: &GitRepoModel, cx: &App) -> Div {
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
                    .on_click(self.listener(move |this, _, window, cx| {
                        this.dispatch(
                            GitPanelAction::ToggleGitStashesCollapsed(&root_toggle),
                            window,
                            cx,
                        );
                    }))
                    .child(tr!(
                        "git.stashes.stashes",
                        chevron,
                        count = view.stashes.len()
                    )),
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

        for entry in view.stashes.iter() {
            list = list.child(self.render_git_stash_row(slot, &repo_root, entry, cx));
        }

        group = group.child(list);
        group
    }

    fn render_git_stash_row(
        &self,
        slot: usize,
        repo_root: &Path,
        entry: &creso_git::StashEntry,
        cx: &App,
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
                            .on_click(self.listener(move |this, _, window, cx| {
                                this.dispatch(
                                    GitPanelAction::StashApply(root_apply.clone(), index),
                                    window,
                                    cx,
                                );
                            }))
                            .child(tr!("git.stashes.apply")),
                    )
                    .child(
                        div()
                            .id(("git-stash-drop", row_id))
                            .px_1()
                            .text_xs()
                            .text_color(muted)
                            .cursor_pointer()
                            .hover(move |s| s.text_color(fg))
                            .on_click(self.listener(move |this, _, window, cx| {
                                this.dispatch(
                                    GitPanelAction::ConfirmGitStashDrop(
                                        root_drop.clone(),
                                        drop_entry.clone(),
                                    ),
                                    window,
                                    cx,
                                );
                            }))
                            .child(tr!("git.stashes.drop")),
                    ),
            )
    }
}
