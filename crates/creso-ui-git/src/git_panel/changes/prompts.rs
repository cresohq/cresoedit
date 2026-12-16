//! Conflict review prompt and the discard confirmation shown above the change list.

use crate::git_panel::host::GitPanelAction;

use gpui_kit::component::{
    ActiveTheme, Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
};
use gpui_kit::{
    App, Div, InteractiveElement, ParentElement, StatefulInteractiveElement, Styled, div,
};

use crate::git_panel::model::GitRepoModel;
use crate::git_panel::view::GitPanelCx;

impl GitPanelCx<'_> {
    pub(in crate::git_panel) fn render_conflict_review(
        &self,
        view: &GitRepoModel,
        cx: &App,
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
                        .disabled(self.model.worktree_active)
                        .on_click(self.listener(move |this, _, window, cx| {
                            this.dispatch(
                                GitPanelAction::OpenConflict(repo_root.clone(), next.clone()),
                                window,
                                cx,
                            );
                        })),
                ),
        )
    }

    pub(in crate::git_panel) fn render_discard_confirm(
        &self,
        view: &GitRepoModel,
        cx: &App,
    ) -> Option<Div> {
        let pending = view.pending_discard.as_ref()?;
        let theme = cx.theme();
        let panel_surface = theme.secondary;
        let danger_surface = theme.danger;
        let danger_text = theme.danger_foreground;
        let body_text = theme.foreground;
        let muted_text = theme.muted_foreground;
        let slot = view.ui_slot;
        let root_confirm = view.root();
        let root_cancel = view.root();

        let prompt = discard_prompt(&pending.items);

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
                                .on_click(self.listener(move |this, _, window, cx| {
                                    this.dispatch(
                                        GitPanelAction::ConfirmGitDiscard(root_confirm.clone()),
                                        window,
                                        cx,
                                    );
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
                                .on_click(self.listener(move |this, _, window, cx| {
                                    this.dispatch(
                                        GitPanelAction::CancelDiscard(&root_cancel),
                                        window,
                                        cx,
                                    );
                                }))
                                .child("Cancel"),
                        ),
                ),
        )
    }
}

/// Confirmation question for discarding `items` (`(path, is_untracked)` pairs).
fn discard_prompt(items: &[(String, bool)]) -> String {
    match items {
        [(path, true)] => format!("Delete untracked file “{path}”?"),
        [(path, false)] => format!("Discard changes to “{path}”?"),
        items if items.iter().all(|(_, untracked)| *untracked) => {
            format!("Delete {} untracked files?", items.len())
        }
        items => format!("Discard changes in {} files?", items.len()),
    }
}

#[cfg(test)]
mod tests {
    use super::discard_prompt;

    fn items(list: &[(&str, bool)]) -> Vec<(String, bool)> {
        list.iter()
            .map(|(path, untracked)| ((*path).to_owned(), *untracked))
            .collect()
    }

    #[test]
    fn single_file_prompts_name_the_file() {
        assert_eq!(
            discard_prompt(&items(&[("notes.txt", true)])),
            "Delete untracked file “notes.txt”?"
        );
        assert_eq!(
            discard_prompt(&items(&[("src/lib.rs", false)])),
            "Discard changes to “src/lib.rs”?"
        );
    }

    #[test]
    fn multi_file_prompts_count_the_files() {
        assert_eq!(
            discard_prompt(&items(&[("a", true), ("b", true)])),
            "Delete 2 untracked files?"
        );
        assert_eq!(
            discard_prompt(&items(&[("a", true), ("b", false), ("c", false)])),
            "Discard changes in 3 files?"
        );
    }
}
