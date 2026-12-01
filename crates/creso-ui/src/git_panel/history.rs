use super::GitPanelSection;
use crate::workspace::CresoWorkspace;
use creso_git::CommitNode;
use gpui_kit::component::ActiveTheme;
use gpui_kit::{
    Context, Div, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement,
    Styled, div, prelude::FluentBuilder as _, px,
};

impl CresoWorkspace {
    pub(super) fn render_git_section_tabs(&self, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let active_surface = theme.secondary;
        let muted = theme.muted_foreground;
        let fg = theme.foreground;

        let changes_active = self.git_panel_section == GitPanelSection::Changes;
        let history_active = self.git_panel_section == GitPanelSection::History;

        div()
            .flex()
            .flex_row()
            .items_center()
            .gap_0p5()
            .child(
                div()
                    .id("git-tab-changes")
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
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.git_panel_section = GitPanelSection::Changes;
                        cx.notify();
                    }))
                    .child("Changes"),
            )
            .child(
                div()
                    .id("git-tab-history")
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
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.git_panel_section = GitPanelSection::History;
                        this.refresh_git_async(window, cx);
                        cx.notify();
                    }))
                    .child("History"),
            )
    }

    pub(super) fn render_git_history(&self, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let fg = theme.foreground;
        let hover = theme.sidebar_accent;

        let mut list = div()
            .id("git-history-scroll")
            .flex()
            .flex_col()
            .size_full()
            .overflow_y_scroll()
            .gap_0p5();

        if self.git_history.is_empty() {
            list = list.child(
                div()
                    .px_2()
                    .py_2()
                    .text_xs()
                    .text_color(muted)
                    .child("No commits yet."),
            );
        } else {
            for (idx, node) in self.git_history.iter().enumerate() {
                list = list.child(self.render_git_history_row(idx, node, fg, muted, hover, cx));
            }
        }

        div().flex_1().min_h(px(0.0)).w_full().child(list)
    }

    fn render_git_history_row(
        &self,
        index: usize,
        node: &CommitNode,
        fg: gpui_kit::Hsla,
        muted: gpui_kit::Hsla,
        hover: gpui_kit::Hsla,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let hash = node.hash.clone();
        let hash_open = node.hash.clone();
        let short = node.short_hash.clone();
        let subject = node.subject.clone();
        let subject_open = node.subject.clone();
        let refs = if node.refs.is_empty() {
            String::new()
        } else {
            node.refs.join(", ")
        };
        let graph = node.graph.clone();
        let is_active = self
            .active_diff
            .as_ref()
            .and_then(|d| d.commit_rev.as_ref())
            == Some(&node.hash);
        let _ = self;

        div()
            .id(("git-history-row", index))
            .flex()
            .flex_col()
            .gap_0p5()
            .px_2()
            .py_1()
            .rounded_sm()
            .cursor_pointer()
            .when(is_active, |row| row.bg(hover))
            .hover(move |s| s.bg(hover))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.git_open_commit_async(hash_open.clone(), subject_open.clone(), window, cx);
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
                    .id(("git-history-create-from", index))
                    .text_xs()
                    .text_color(muted)
                    .cursor_pointer()
                    .hover(move |s| s.text_color(fg))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.open_create_branch(Some(hash.clone()), window, cx);
                    }))
                    .child("Create branch from…"),
            )
    }
}
