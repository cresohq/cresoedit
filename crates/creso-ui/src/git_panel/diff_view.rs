//! The Git diff preview in the center pane: header row and diff or image body.
//!
//! In the header the title takes only the space the buttons leave and truncates. Actions that do
//! not fit (see [`DiffHeaderMeasure`]) move into a `…` menu before the close button, which always
//! stays. A canvas measures the header while it paints and asks for one more render only when
//! the measured width changes which actions fit.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use super::diff_header::{
    CLOSE_LABEL, DiffHeaderAction, DiffHeaderKind, DiffHeaderMeasure, DiffScope,
    OVERFLOW_BUTTON_REMS, TEXT_REMS, header_actions,
};
use super::{ActiveDiffView, ActiveImageDiff};
use crate::workspace::CresoWorkspace;
use gpui_kit::base::ElementExt as _;
use gpui_kit::component::{
    ActiveTheme, Sizable as _,
    button::{Button, ButtonVariants as _},
    diff::{Diff, DiffLineRange, DiffMode, DiffState},
    menu::{DropdownMenu as _, PopupMenuItem},
    tooltip::Tooltip,
};
use gpui_kit::{
    Anchor, App, Bounds, Context, Div, Entity, Image, InteractiveElement, IntoElement, ObjectFit,
    ParentElement, Pixels, SharedString, Stateful, StatefulInteractiveElement, Styled, StyledImage,
    TextRun, WeakEntity, Window, black, canvas, div, img, px, relative, rems,
};

impl CresoWorkspace {
    fn diff_header_button(
        id: &'static str,
        label: &'static str,
        on_click: impl Fn(&mut Self, &mut Window, &mut Context<'_, Self>) + 'static,
        cx: &Context<'_, Self>,
    ) -> Stateful<Div> {
        let theme = cx.theme();
        let button_surface = theme.secondary;
        let button_hover = theme.secondary_hover;
        let button_text = theme.secondary_foreground;

        div()
            .id(id)
            .debug_selector(|| id.into())
            .flex_shrink_0()
            .whitespace_nowrap()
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

    /// Runs a header action on the diff that is open.
    fn run_diff_header_action(
        &mut self,
        action: DiffHeaderAction,
        selection: Option<DiffLineRange>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(diff) = &self.git.active_diff else {
            return;
        };
        let repo_root = diff.repo_root.clone();
        let rel_path = diff.rel_path.clone();
        let commit_rev = diff.commit_rev.clone();
        match action {
            DiffHeaderAction::ToggleMode { .. } => self.toggle_diff_mode(cx),
            DiffHeaderAction::ApplyHunk { staged } => {
                self.git_apply_selected_hunk_async(staged, false, selection, window, cx);
            }
            DiffHeaderAction::DiscardHunk => {
                self.git_apply_selected_hunk_async(false, true, selection, window, cx);
            }
            DiffHeaderAction::StageFile { staged: true } => {
                self.git_unstage_file_async(repo_root, rel_path, window, cx);
            }
            DiffHeaderAction::StageFile { staged: false } => {
                self.git_stage_file_async(repo_root, rel_path, window, cx);
            }
            DiffHeaderAction::BranchFrom => {
                if let Some(rev) = commit_rev {
                    self.open_create_branch(repo_root, Some(rev), window, cx);
                }
            }
            DiffHeaderAction::OpenInEditor => {
                self.open_git_file_in_editor(&repo_root, &rel_path, window, cx);
            }
        }
    }

    fn diff_line_selection(&self, cx: &App) -> Option<DiffLineRange> {
        self.git
            .active_diff
            .as_ref()?
            .state
            .as_ref()?
            .read(cx)
            .selected_lines()
    }

    /// The `…` button listing the actions that did not fit.
    fn render_diff_overflow_menu(
        hidden: Vec<DiffHeaderAction>,
        diff: &ActiveDiffView,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let workspace = cx.weak_entity();
        let state = diff.state.as_ref().map(Entity::downgrade);
        let state_id = state.as_ref().map(WeakEntity::entity_id);
        let fingerprint = diff.content_fingerprint;
        Button::new("diff-header-more")
            .debug_selector(|| "diff-header-more".into())
            .xsmall()
            .secondary()
            .label("…")
            .tooltip("More actions")
            .w(rems(OVERFLOW_BUTTON_REMS))
            .flex_shrink_0()
            .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, cx| {
                // Clicking a menu item can clear the diff selection after the menu opens.
                let selection = state
                    .as_ref()
                    .and_then(WeakEntity::upgrade)
                    .and_then(|state| state.read(cx).selected_lines());
                for &action in &hidden {
                    let workspace = workspace.clone();
                    let selection = selection.clone();
                    menu = menu.item(PopupMenuItem::new(action.label()).on_click(
                        move |_, window, cx| {
                            let _ = workspace.update(cx, |this, cx| {
                                // A live refresh can replace the hunks while the menu is open.
                                if matches!(
                                    action,
                                    DiffHeaderAction::ApplyHunk { .. }
                                        | DiffHeaderAction::DiscardHunk
                                ) && !this.git.active_diff.as_ref().is_some_and(|diff| {
                                    diff.state.as_ref().map(Entity::entity_id) == state_id
                                        && diff.content_fingerprint == fingerprint
                                }) {
                                    this.set_info(String::from(
                                        "Diff changed. Select the hunk again.",
                                    ));
                                    cx.notify();
                                    return;
                                }
                                this.run_diff_header_action(action, selection.clone(), window, cx);
                            });
                        },
                    ));
                }
                menu
            })
    }

    fn render_diff_header(
        diff: &ActiveDiffView,
        measure: &Rc<RefCell<DiffHeaderMeasure>>,
        cx: &Context<'_, Self>,
    ) -> Div {
        let theme = cx.theme();
        let header_surface = theme.sidebar;
        let border_color = theme.border;
        let heading_text = theme.foreground;
        let muted_text = theme.muted_foreground;

        let scope = DiffScope::of(diff);
        let kind = DiffHeaderKind {
            scope,
            split: diff
                .state
                .as_ref()
                .map(|state| matches!(state.read(cx).mode(), DiffMode::Split)),
            image: diff.image.is_some(),
            has_hunks: !diff.hunks.is_empty(),
        };
        let actions = header_actions(kind);
        let inline = measure.borrow().inline_count(&actions);
        let (shown, hidden) = actions
            .split_at_checked(inline)
            .unwrap_or((actions.as_slice(), &[]));

        let mut buttons = div()
            .keep_text_selection("diff-header-actions")
            .flex()
            .flex_row()
            .items_center()
            .gap_1p5()
            .min_w(px(0.0))
            .overflow_hidden();
        for &action in shown {
            buttons = buttons.child(Self::diff_header_button(
                action.id(),
                action.label(),
                move |this, window, cx| {
                    let selection = this.diff_line_selection(cx);
                    this.run_diff_header_action(action, selection, window, cx);
                },
                cx,
            ));
        }
        if !hidden.is_empty() {
            buttons = buttons.child(Self::render_diff_overflow_menu(hidden.to_vec(), diff, cx));
        }
        let close =
            Self::diff_header_button("diff-close-btn", CLOSE_LABEL, Self::close_diff_view, cx)
                .ml_1p5();

        div()
            .debug_selector(|| "diff-header".into())
            .relative()
            .flex()
            .flex_row()
            .items_center()
            .flex_shrink_0()
            .h(px(36.0))
            .px_3()
            .bg(header_surface)
            .border_b_1()
            .border_color(border_color)
            .child(Self::render_diff_title(
                diff,
                scope,
                heading_text,
                muted_text,
            ))
            .child(buttons)
            .child(close)
            .child(
                canvas(
                    measure_diff_header(measure.clone(), actions, inline),
                    |_, (), _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
    }

    /// `Diff: <path>` and the scope label, truncated to the space the buttons leave. The full
    /// path is in the tooltip.
    fn render_diff_title(
        diff: &ActiveDiffView,
        scope: DiffScope,
        heading_text: gpui_kit::Hsla,
        muted_text: gpui_kit::Hsla,
    ) -> impl IntoElement {
        let title_prefix = if diff.image.is_some() {
            "Image"
        } else if diff.commit_rev.is_some() {
            "Commit"
        } else if diff.is_conflict {
            "Conflict"
        } else {
            "Diff"
        };
        let path = SharedString::from(diff.rel_path.clone());

        div()
            .id("diff-header-title")
            .debug_selector(|| "diff-header-title".into())
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .flex_1()
            .min_w(px(0.0))
            .overflow_hidden()
            .mr_2()
            .tooltip(move |window, cx| Tooltip::new(path.clone()).build(window, cx))
            .child(
                div()
                    .min_w(px(0.0))
                    .truncate()
                    .text_xs()
                    .text_color(heading_text)
                    .child(format!("{title_prefix}: {}", diff.rel_path)),
            )
            .child(
                div()
                    .min_w(px(0.0))
                    .truncate()
                    .text_xs()
                    .text_color(muted_text)
                    .child(scope.label()),
            )
    }

    pub(crate) fn render_diff_pane(
        diff: &ActiveDiffView,
        header_measure: &Rc<RefCell<DiffHeaderMeasure>>,
        cx: &Context<'_, Self>,
    ) -> Div {
        let muted_text = cx.theme().muted_foreground;
        let header = Self::render_diff_header(diff, header_measure, cx);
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

/// Measures the painted header and renders the workspace again when the width changes how many
/// of `actions` fit (`shown` is how many this render showed inline).
fn measure_diff_header(
    measure: Rc<RefCell<DiffHeaderMeasure>>,
    actions: Vec<DiffHeaderAction>,
    shown: usize,
) -> impl FnOnce(Bounds<Pixels>, &mut Window, &mut App) + 'static {
    move |bounds, window, _| {
        let Ok(mut measure) = measure.try_borrow_mut() else {
            return;
        };
        let rem = f32::from(window.rem_size());
        let font = window.text_style().font();
        let font_size = px(rem * TEXT_REMS);
        let text_system = window.text_system().clone();
        measure.update(f32::from(bounds.size.width), rem, |label| {
            let run = TextRun {
                len: label.len(),
                font: font.clone(),
                color: black(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let line =
                text_system.shape_line(SharedString::new_static(label), font_size, &[run], None);
            f32::from(line.width())
        });
        if measure.inline_count(&actions) != shown {
            window.request_animation_frame();
        }
    }
}
