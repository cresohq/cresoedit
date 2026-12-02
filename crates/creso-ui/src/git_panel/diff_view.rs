use std::sync::Arc;

use super::{ActiveDiffView, ActiveImageDiff};
use crate::workspace::CresoWorkspace;
use gpui_kit::component::{
    ActiveTheme,
    diff::{Diff, DiffMode},
};
use gpui_kit::{
    Context, Div, Image, InteractiveElement, IntoElement, ObjectFit, ParentElement,
    StatefulInteractiveElement, Styled, StyledImage, Window, div, img, px, relative,
};

impl CresoWorkspace {
    fn diff_header_button(
        id: &'static str,
        label: &'static str,
        on_click: impl Fn(&mut Self, &mut Window, &mut Context<'_, Self>) + 'static,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let button_surface = theme.secondary;
        let button_hover = theme.secondary_hover;
        let button_text = theme.secondary_foreground;

        div()
            .id(id)
            .px_2()
            .py_0p5()
            .rounded_sm()
            .bg(button_surface)
            .text_xs()
            .text_color(button_text)
            .cursor_pointer()
            .hover(move |s| s.bg(button_hover))
            .on_click(cx.listener(move |this, _, window, cx| {
                on_click(this, window, cx);
            }))
            .child(label)
    }

    fn render_diff_header_actions(
        diff: &ActiveDiffView,
        mode_label: Option<&'static str>,
        cx: &Context<'_, Self>,
    ) -> Div {
        let repo_root_stage = diff.repo_root.clone();
        let repo_root_branch = diff.repo_root.clone();
        let repo_root_open = diff.repo_root.clone();
        let rel_for_open = diff.rel_path.clone();
        let rel_for_stage = diff.rel_path.clone();
        let is_staged = diff.staged;
        let is_conflict = diff.is_conflict;
        let is_commit = diff.commit_rev.is_some();
        let is_image = diff.image.is_some();
        let can_hunk =
            !is_conflict && !is_commit && !is_image && !diff.untracked && !diff.hunks.is_empty();

        let mut actions = div().flex().flex_row().items_center().gap_1p5();

        if let Some(mode_label) = mode_label {
            actions = actions.child(Self::diff_header_button(
                "diff-toggle-mode",
                mode_label,
                |this, _, cx| this.toggle_diff_mode(cx),
                cx,
            ));
        }

        if can_hunk {
            let hunk_label = if is_staged {
                "Unstage Hunk"
            } else {
                "Stage Hunk"
            };
            actions = actions.child(Self::diff_header_button(
                "diff-hunk-apply",
                hunk_label,
                move |this, window, cx| {
                    this.git_apply_selected_hunk_async(is_staged, false, window, cx);
                },
                cx,
            ));
            if !is_staged {
                actions = actions.child(Self::diff_header_button(
                    "diff-hunk-discard",
                    "Discard Hunk",
                    |this, window, cx| {
                        this.git_apply_selected_hunk_async(false, true, window, cx);
                    },
                    cx,
                ));
            }
        }

        if !is_conflict && !is_commit {
            actions = actions.child(Self::diff_header_button(
                "diff-stage-toggle",
                if is_staged { "Unstage" } else { "Stage" },
                move |this, window, cx| {
                    if is_staged {
                        this.git_unstage_file_async(
                            repo_root_stage.clone(),
                            rel_for_stage.clone(),
                            window,
                            cx,
                        );
                    } else {
                        this.git_stage_file_async(
                            repo_root_stage.clone(),
                            rel_for_stage.clone(),
                            window,
                            cx,
                        );
                    }
                },
                cx,
            ));
        }

        if let Some(rev) = diff.commit_rev.clone() {
            actions = actions.child(Self::diff_header_button(
                "diff-commit-branch-from",
                "Branch from…",
                move |this, window, cx| {
                    this.open_create_branch(
                        repo_root_branch.clone(),
                        Some(rev.clone()),
                        window,
                        cx,
                    );
                },
                cx,
            ));
        }

        actions
            .child(Self::diff_header_button(
                "diff-open-in-editor",
                "Open in Editor",
                move |this, window, cx| {
                    this.open_git_file_in_editor(&repo_root_open, &rel_for_open, window, cx);
                },
                cx,
            ))
            .child(Self::diff_header_button(
                "diff-close-btn",
                "×",
                Self::close_diff_view,
                cx,
            ))
    }

    pub(crate) fn render_diff_pane(diff: &ActiveDiffView, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let header_surface = theme.sidebar;
        let border_color = theme.border;
        let heading_text = theme.foreground;
        let muted_text = theme.muted_foreground;

        let mode_label = diff
            .state
            .as_ref()
            .map(|state| match state.read(cx).mode() {
                DiffMode::Split => "View: Split",
                _ => "View: Unified",
            });
        let scope_label = if diff.commit_rev.is_some() {
            "Commit"
        } else if diff.is_conflict {
            "Conflict"
        } else if diff.staged {
            "Staged"
        } else if diff.untracked {
            "Untracked"
        } else {
            "Unstaged"
        };
        let title_prefix = if diff.image.is_some() {
            "Image"
        } else if diff.commit_rev.is_some() {
            "Commit"
        } else if diff.is_conflict {
            "Conflict"
        } else {
            "Diff"
        };

        let header = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .h(px(36.0))
            .px_3()
            .bg(header_surface)
            .border_b_1()
            .border_color(border_color)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .text_color(heading_text)
                            .child(format!("{title_prefix}: {}", diff.rel_path)),
                    )
                    .child(div().text_xs().text_color(muted_text).child(scope_label)),
            )
            .child(Self::render_diff_header_actions(diff, mode_label, cx));

        let body = match (&diff.image, &diff.state) {
            (Some(image), _) => Self::render_image_diff_body(image, cx),
            (None, Some(state)) => div().flex_1().min_h(px(0.0)).size_full().child(
                Diff::new(state)
                    .line_number(true)
                    .syntax_highlight(true)
                    .header_visible(false)
                    .size_full(),
            ),
            (None, None) => div()
                .flex_1()
                .min_h(px(0.0))
                .size_full()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .text_sm()
                        .text_color(muted_text)
                        .child("No diff content"),
                ),
        };

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .size_full()
            .child(header)
            .child(body)
    }

    fn render_image_diff_body(image: &ActiveImageDiff, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let border = theme.border;

        match (&image.old, &image.new) {
            (Some(old), Some(new)) => div()
                .flex()
                .flex_row()
                .flex_1()
                .min_h(px(0.0))
                .size_full()
                .child(Self::render_image_diff_side(
                    "Before",
                    old.clone(),
                    border,
                    muted,
                ))
                .child(div().w(px(1.0)).h_full().bg(border).flex_shrink_0())
                .child(Self::render_image_diff_side(
                    "After",
                    new.clone(),
                    border,
                    muted,
                )),
            (None, Some(new)) => div().flex().flex_1().min_h(px(0.0)).size_full().child(
                Self::render_image_diff_side("Added", new.clone(), border, muted),
            ),
            (Some(old), None) => div().flex().flex_1().min_h(px(0.0)).size_full().child(
                Self::render_image_diff_side("Deleted", old.clone(), border, muted),
            ),
            (None, None) => div()
                .flex()
                .flex_1()
                .min_h(px(0.0))
                .size_full()
                .items_center()
                .justify_center()
                .child(div().text_sm().text_color(muted).child("No image content")),
        }
    }

    fn render_image_diff_side(
        label: &'static str,
        image: Arc<Image>,
        border: gpui_kit::Hsla,
        muted: gpui_kit::Hsla,
    ) -> Div {
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.0))
            .min_h(px(0.0))
            .size_full()
            .child(
                div()
                    .px_3()
                    .py_1()
                    .border_b_1()
                    .border_color(border)
                    .text_xs()
                    .text_color(muted)
                    .child(label),
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h(px(0.0))
                    .size_full()
                    .items_center()
                    .justify_center()
                    .p_4()
                    .child(
                        img(image)
                            .object_fit(ObjectFit::Contain)
                            .w(relative(1.0))
                            .h(relative(1.0))
                            .max_w(relative(1.0))
                            .max_h(relative(1.0)),
                    ),
            )
    }
}
