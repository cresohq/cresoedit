use super::{GitOperationStatus, GitRemoteOperation};
use crate::workspace::CresoWorkspace;
use creso_git::{PullMode, RepoSummary};
use gpui_kit::component::{
    ActiveTheme, Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
};
use gpui_kit::{
    Context, Div, InteractiveElement, ParentElement, StatefulInteractiveElement, Styled, div,
    prelude::FluentBuilder as _,
};

impl CresoWorkspace {
    pub(super) fn render_git_operation_banner(
        summary: &RepoSummary,
        cx: &Context<'_, Self>,
    ) -> Option<Div> {
        if !summary.in_merge && !summary.in_rebase {
            return None;
        }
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
        if summary.in_rebase {
            row = row.child(
                div()
                    .id("git-continue-rebase")
                    .px_2()
                    .py_0p5()
                    .rounded_sm()
                    .bg(button_surface)
                    .text_xs()
                    .text_color(button_text)
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.git_continue_rebase_async(window, cx);
                    }))
                    .child("Continue"),
            );
        }
        row = row.child(
            div()
                .id("git-abort-operation")
                .px_2()
                .py_0p5()
                .rounded_sm()
                .bg(danger)
                .text_xs()
                .text_color(danger_fg)
                .cursor_pointer()
                .on_click(cx.listener(|this, _, window, cx| {
                    this.git_abort_operation_async(window, cx);
                }))
                .child("Abort"),
        );
        Some(row)
    }
    pub(super) fn render_git_header(&self, summary: &RepoSummary, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let heading_color = theme.foreground;
        let muted_color = theme.muted_foreground;
        let button_surface = theme.secondary;
        let button_hover = theme.secondary_hover;
        let button_text = theme.secondary_foreground;
        let _ = self;

        let sync_badge = match (summary.ahead, summary.behind) {
            (0, 0) => String::new(),
            (ahead, 0) => format!("↑{ahead}"),
            (0, behind) => format!("↓{behind}"),
            (ahead, behind) => format!("↑{ahead} ↓{behind}"),
        };

        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .id("git-branch-header-btn")
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1()
                            .px_2()
                            .py_0p5()
                            .rounded_sm()
                            .bg(button_surface)
                            .text_xs()
                            .text_color(heading_color)
                            .cursor_pointer()
                            .hover(move |s| s.bg(button_hover))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_branch_switcher(window, cx);
                            }))
                            .child(format!("⎇ {}", summary.branch))
                            .child(div().text_xs().text_color(muted_color).child(sync_badge)),
                    )
                    .child(
                        div()
                            .id("git-refresh-btn")
                            .px_2()
                            .py_0p5()
                            .rounded_sm()
                            .bg(button_surface)
                            .text_xs()
                            .text_color(button_text)
                            .cursor_pointer()
                            .hover(move |s| s.bg(button_hover))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.refresh_git_async(window, cx);
                            }))
                            .child("↻"),
                    ),
            )
            .when(!summary.detached && summary.upstream.is_none(), |header| {
                header.child(
                    div()
                        .text_xs()
                        .text_color(muted_color)
                        .child("Local branch · No upstream"),
                )
            })
            .child(self.render_git_remote_toolbar(summary, cx))
            .children(self.render_git_remote_notice(summary, cx))
    }

    fn render_git_remote_toolbar(&self, summary: &RepoSummary, cx: &Context<'_, Self>) -> Div {
        let busy = matches!(
            self.git_operation_status,
            Some(GitOperationStatus::Running(_))
        );
        let can_merge = !(summary.detached
            || summary.in_merge
            || summary.in_rebase
            || !summary.conflicted.is_empty());
        let can_pull = can_merge && summary.upstream.is_some();
        let (push_label, push_op) = if summary.upstream.is_some() {
            ("Push", GitRemoteOperation::Push)
        } else {
            ("Publish Branch", GitRemoteOperation::Publish)
        };

        div()
            .flex()
            .flex_wrap()
            .gap_1()
            .child(
                Button::new("git-sync-btn")
                    .xsmall()
                    .primary()
                    .label("Sync")
                    .tooltip("Pull upstream commits, then push local commits")
                    .disabled(busy || !can_pull || !summary.conflicted.is_empty())
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.run_git_remote_async(GitRemoteOperation::Sync, window, cx);
                    })),
            )
            .child(
                Button::new("git-merge-btn")
                    .xsmall()
                    .secondary()
                    .label("Merge…")
                    .tooltip("Choose a branch to merge into the current branch")
                    .disabled(busy || !can_merge)
                    .on_click(
                        cx.listener(|this, _, window, cx| this.open_merge_picker(window, cx)),
                    ),
            )
            .child(Self::git_remote_button(
                "git-fetch-btn",
                "Fetch",
                "Update remote branch information",
                GitRemoteOperation::Fetch,
                busy,
                cx,
            ))
            .child(Self::git_remote_button(
                "git-pull-btn",
                "Pull",
                "Fetch and merge upstream commits",
                GitRemoteOperation::Pull(PullMode::Merge),
                busy || !can_pull,
                cx,
            ))
            .child(Self::git_remote_button(
                "git-pull-rebase-btn",
                "Pull with Rebase",
                "Replay local commits on the upstream branch",
                GitRemoteOperation::Pull(PullMode::Rebase),
                busy || !can_pull,
                cx,
            ))
            .child(Self::git_remote_button(
                "git-push-btn",
                push_label,
                "Send local commits to the remote",
                push_op,
                busy || summary.detached || summary.in_merge || summary.in_rebase,
                cx,
            ))
            .child(
                Button::new("git-stash-btn")
                    .xsmall()
                    .secondary()
                    .label("Stash")
                    .disabled(busy)
                    .on_click(
                        cx.listener(|this, _, window, cx| this.git_stash_push_async(window, cx)),
                    ),
            )
            .child(
                Button::new("git-stash-pop-btn")
                    .xsmall()
                    .secondary()
                    .label("Pop")
                    .disabled(busy)
                    .on_click(
                        cx.listener(|this, _, window, cx| this.git_stash_pop_async(window, cx)),
                    ),
            )
    }

    fn git_remote_button(
        id: &'static str,
        label: &'static str,
        tooltip: &'static str,
        operation: GitRemoteOperation,
        disabled: bool,
        cx: &Context<'_, Self>,
    ) -> Button {
        Button::new(id)
            .xsmall()
            .secondary()
            .label(label)
            .tooltip(tooltip)
            .disabled(disabled)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.run_git_remote_async(operation, window, cx);
            }))
    }

    fn render_git_remote_notice(
        &self,
        summary: &RepoSummary,
        cx: &Context<'_, Self>,
    ) -> Option<Div> {
        let theme = cx.theme();
        let (message, is_error) = match &self.git_operation_status {
            Some(GitOperationStatus::Running(message)) => ((*message).to_owned(), false),
            Some(GitOperationStatus::Finished(Ok(message))) => (message.clone(), false),
            Some(GitOperationStatus::Finished(Err(error))) => (error.clone(), true),
            None if summary.ahead > 0 && summary.behind > 0 => (
                "Branch has incoming and outgoing commits. Pull before pushing.".to_owned(),
                false,
            ),
            None => return None,
        };
        Some(
            div()
                .text_xs()
                .text_color(if is_error {
                    theme.danger
                } else {
                    theme.muted_foreground
                })
                .child(
                    div()
                        .id("git-remote-notice")
                        .max_h(gpui_kit::px(104.0))
                        .overflow_y_scroll()
                        .child(message),
                ),
        )
    }
}
