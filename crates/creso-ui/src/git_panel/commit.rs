use super::GitOperationStatus;
use crate::workspace::CresoWorkspace;
use creso_git::RepoSummary;
use gpui_kit::component::{
    ActiveTheme, Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    input::Input,
};
use gpui_kit::{
    Context, Div, InteractiveElement, ParentElement, StatefulInteractiveElement, Styled, div,
};

impl CresoWorkspace {
    pub(super) fn render_git_commit_box(
        &self,
        summary: &RepoSummary,
        cx: &Context<'_, Self>,
    ) -> Div {
        let workspace = cx.weak_entity();
        let remote_running = matches!(
            self.git_operation_status,
            Some(GitOperationStatus::Running(_))
        );
        let (can_amend, can_undo) = commit_action_availability(summary, remote_running);

        div()
            .flex()
            .flex_col()
            .gap_1p5()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .child(div().flex_1().child(Input::new(&self.git_commit_input)))
                    .child(
                        Button::new("git-ai-commit")
                            .xsmall()
                            .secondary()
                            .label("AI")
                            .tooltip("Generate commit message with the configured agent")
                            .loading(self.ai_commit_gen.is_busy())
                            .disabled(self.ai_commit_gen.is_busy())
                            .on_click(move |_, window, cx| {
                                let _ = workspace.update(cx, |this, cx| {
                                    this.git_generate_commit_message_async(window, cx);
                                });
                            }),
                    ),
            )
            .child(Self::render_commit_actions(can_amend, can_undo, cx))
    }

    fn render_commit_actions(can_amend: bool, can_undo: bool, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let cta_surface = theme.primary;
        let cta_text = theme.primary_foreground;
        let button_surface = theme.secondary;
        let button_hover = theme.secondary_hover;
        let button_text = theme.secondary_foreground;
        div()
            .flex()
            .flex_row()
            .gap_1()
            .child(
                div()
                    .id("git-commit-submit")
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .bg(cta_surface)
                    .text_xs()
                    .text_color(cta_text)
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.git_commit_async(window, cx);
                    }))
                    .child("Commit"),
            )
            .child(
                div()
                    .id("git-amend-commit")
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .bg(button_surface)
                    .text_xs()
                    .text_color(button_text)
                    .cursor_pointer()
                    .opacity(if can_amend { 1.0 } else { 0.45 })
                    .hover(move |s| s.bg(button_hover))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if can_amend {
                            this.git_amend_async(window, cx);
                        }
                    }))
                    .child("Amend"),
            )
            .child(
                div()
                    .id("git-undo-commit")
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .bg(button_surface)
                    .text_xs()
                    .text_color(button_text)
                    .cursor_pointer()
                    .opacity(if can_undo { 1.0 } else { 0.45 })
                    .hover(move |s| s.bg(button_hover))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if can_undo {
                            this.git_undo_last_commit_async(false, window, cx);
                        }
                    }))
                    .child("Undo Commit"),
            )
    }
}

const fn commit_action_availability(summary: &RepoSummary, remote_running: bool) -> (bool, bool) {
    let can_amend = !(summary.detached
        || summary.in_merge
        || summary.in_rebase
        || (summary.upstream.is_some() && summary.ahead == 0));
    (can_amend, can_amend && !remote_running)
}

#[cfg(test)]
mod tests {
    use super::commit_action_availability;
    use creso_git::RepoSummary;

    fn empty_summary() -> RepoSummary {
        RepoSummary {
            repo_root: std::path::PathBuf::new(),
            branch: String::from("main"),
            detached: false,
            upstream: None,
            ahead: 0,
            behind: 0,
            staged: Vec::new(),
            unstaged: Vec::new(),
            untracked: Vec::new(),
            conflicted: Vec::new(),
            in_merge: false,
            in_rebase: false,
        }
    }

    #[test]
    fn permits_amend_and_undo_for_local_commits() {
        let summary = empty_summary();
        assert_eq!(commit_action_availability(&summary, false), (true, true));
        assert_eq!(commit_action_availability(&summary, true), (true, false));
        let ahead = RepoSummary {
            upstream: Some(String::from("origin/main")),
            ahead: 1,
            ..summary
        };
        assert_eq!(commit_action_availability(&ahead, false), (true, true));
    }

    #[test]
    fn disables_amend_and_undo_during_special_states_or_at_upstream() {
        for summary in [
            RepoSummary {
                detached: true,
                ..empty_summary()
            },
            RepoSummary {
                in_merge: true,
                ..empty_summary()
            },
            RepoSummary {
                in_rebase: true,
                ..empty_summary()
            },
            RepoSummary {
                upstream: Some(String::from("origin/main")),
                ..empty_summary()
            },
        ] {
            assert_eq!(commit_action_availability(&summary, false), (false, false));
        }
    }
}
