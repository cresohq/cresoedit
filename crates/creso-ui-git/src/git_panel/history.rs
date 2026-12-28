use crate::git_panel::host::GitPanelAction;
use std::path::Path;

use super::GitPanelSection;
use super::model::GitRepoModel;
use super::submodules::scoped_row_id;
use super::view::GitPanelCx;
use creso_git::CommitNode;
use creso_kit::component::ActiveTheme;
use creso_kit::{
    App, Div, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    div, prelude::FluentBuilder as _, px,
};

impl GitPanelCx<'_> {
    pub(super) fn render_git_section_tabs(&self, view: &GitRepoModel, cx: &App) -> Div {
        let _ = self;
        let theme = cx.theme();
        let active_surface = theme.secondary;
        let muted = theme.muted_foreground;
        let fg = theme.foreground;
        let slot = view.ui_slot;
        let root_changes = view.root();
        let root_history = view.root();

        let changes_active = view.section == GitPanelSection::Changes;
        let history_active = view.section == GitPanelSection::History;

        div()
            .flex()
            .flex_row()
            .items_center()
            .gap_0p5()
            .child(
                div()
                    .id(("git-tab-changes", slot))
                    .px_1p5()
                    .py_0p5()
                    .rounded_sm()
                    .bg(if changes_active {
                        active_surface
                    } else {
                        theme.sidebar
                    })
                    .text_xs()
                    .text_color(if changes_active { fg } else { muted })
                    .cursor_pointer()
                    .on_click(self.listener(move |this, _, window, cx| {
                        this.dispatch(
                            GitPanelAction::ShowSection(&root_changes, GitPanelSection::Changes),
                            window,
                            cx,
                        );
                    }))
                    .child(tr!("git.history.changes")),
            )
            .child(
                div()
                    .id(("git-tab-history", slot))
                    .px_1p5()
                    .py_0p5()
                    .rounded_sm()
                    .bg(if history_active {
                        active_surface
                    } else {
                        theme.sidebar
                    })
                    .text_xs()
                    .text_color(if history_active { fg } else { muted })
                    .cursor_pointer()
                    .on_click(self.listener(move |this, _, window, cx| {
                        this.dispatch(
                            GitPanelAction::ShowSection(&root_history, GitPanelSection::History),
                            window,
                            cx,
                        );
                    }))
                    .child(tr!("git.history.history")),
            )
    }

    pub(super) fn render_git_history(
        &self,
        view: &GitRepoModel,
        multi_repo: bool,
        cx: &App,
    ) -> Div {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let fg = theme.foreground;
        let hover = theme.sidebar_accent;
        let slot = view.ui_slot;
        let repo_root = view.root();

        let mut list = div()
            .id(("git-history-scroll", slot))
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .gap_0p5()
            .when(multi_repo, |d| d.max_h(px(260.0)))
            .when(!multi_repo, Styled::size_full);

        if view.history.is_empty() {
            list = list.child(
                div()
                    .px_2()
                    .py_2()
                    .text_xs()
                    .text_color(muted)
                    .child(tr!("git.history.no_commits_yet")),
            );
        } else {
            for (idx, node) in view.history.iter().enumerate() {
                list = list.child(
                    self.render_git_history_row(slot, &repo_root, idx, node, fg, muted, hover),
                );
            }
        }

        if multi_repo {
            return div().w_full().child(list);
        }

        div().flex_1().min_h(px(0.0)).w_full().child(list)
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Compact row renderer forwarding repo slot, root, commit node, and theme colors"
    )]
    fn render_git_history_row(
        &self,
        slot: usize,
        repo_root: &Path,
        index: usize,
        node: &CommitNode,
        fg: creso_kit::Hsla,
        muted: creso_kit::Hsla,
        hover: creso_kit::Hsla,
    ) -> impl IntoElement {
        let row_id = scoped_row_id(slot, index);
        let hash = node.hash.clone();
        let hash_open = node.hash.clone();
        let short = node.short_hash.clone();
        let subject = node.subject.clone();
        let subject_open = node.subject.clone();
        let root_open = repo_root.to_path_buf();
        let root_branch = repo_root.to_path_buf();
        let refs = if node.refs.is_empty() {
            String::new()
        } else {
            node.refs.join(", ")
        };
        let graph = node.graph.clone();
        let is_active = self.model.is_active_commit(repo_root, &node.hash);

        div()
            .id(("git-history-row", row_id))
            .flex()
            .flex_col()
            .gap_0p5()
            .px_2()
            .py_1()
            .rounded_sm()
            .cursor_pointer()
            .when(is_active, |row| row.bg(hover))
            .hover(move |s| s.bg(hover))
            .on_click(self.listener(move |this, _, window, cx| {
                this.dispatch(
                    GitPanelAction::OpenCommit(
                        root_open.clone(),
                        hash_open.clone(),
                        subject_open.clone(),
                    ),
                    window,
                    cx,
                );
            }))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .font_family("Geist Mono")
                            .text_xs()
                            .text_color(muted)
                            .child(if graph.is_empty() {
                                String::from("*")
                            } else {
                                graph
                            }),
                    )
                    .child(
                        div()
                            .font_family("Geist Mono")
                            .text_xs()
                            .text_color(muted)
                            .child(short),
                    )
                    .child(div().text_xs().text_color(fg).child(subject)),
            )
            .when(!refs.is_empty(), |row| {
                row.child(div().text_xs().text_color(muted).child(refs))
            })
            .child(
                div()
                    .id(("git-history-create-from", row_id))
                    .text_xs()
                    .text_color(muted)
                    .cursor_pointer()
                    .hover(move |s| s.text_color(fg))
                    .on_click(self.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.dispatch(
                            GitPanelAction::OpenCreateBranch(
                                root_branch.clone(),
                                Some(hash.clone()),
                            ),
                            window,
                            cx,
                        );
                    }))
                    .child(tr!("git.history.create_branch_from")),
            )
    }
}
