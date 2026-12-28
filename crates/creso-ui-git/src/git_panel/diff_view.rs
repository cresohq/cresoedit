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

use creso_kit::base::ElementExt as _;
use creso_kit::component::{
    ActiveTheme, Sizable as _,
    button::{Button, ButtonVariants as _},
    diff::{Diff, DiffLineRange, DiffMode},
    menu::{DropdownMenu as _, PopupMenuItem},
    tooltip::Tooltip,
};
use creso_kit::{
    Anchor, AnyElement, App, Bounds, Div, Entity, EntityId, Image, InteractiveElement, IntoElement,
    ObjectFit, ParentElement, Pixels, SharedString, Stateful, StatefulInteractiveElement, Styled,
    StyledImage, TextRun, WeakEntity, Window, black, canvas, div, img, prelude::FluentBuilder as _,
    px, relative, rems,
};

/// Height of the header row.
pub const HEADER_HEIGHT: f32 = 36.0;

/// A diff revision, used to reject a stale menu action after a live refresh.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiffVersion {
    state_id: Option<EntityId>,
    fingerprint: u64,
}

impl DiffVersion {
    pub fn of(diff: &ActiveDiffView) -> Self {
        Self {
            state_id: diff.state.as_ref().map(Entity::entity_id),
            fingerprint: diff.content_fingerprint,
        }
    }
}

#[derive(Debug)]
pub enum DiffPaneAction {
    Close,
    Inline(DiffHeaderAction),
    Overflow {
        action: DiffHeaderAction,
        selection: Option<DiffLineRange>,
        version: DiffVersion,
    },
}

fn diff_header_button(
    id: &'static str,
    label: &'static str,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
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
        .on_click(move |_, window, cx| on_click(window, cx))
        .child(label)
}

/// The `…` button listing the actions that did not fit.
fn render_diff_overflow_menu(
    hidden: Vec<DiffHeaderAction>,
    diff: &ActiveDiffView,
    host: impl Fn(DiffPaneAction, &mut Window, &mut App) + Clone + 'static,
) -> impl IntoElement {
    let version = DiffVersion::of(diff);
    let state = diff.state.as_ref().map(Entity::downgrade);
    Button::new("diff-header-more")
        .debug_selector(|| "diff-header-more".into())
        .xsmall()
        .secondary()
        .label("…")
        .tooltip(tr!("git.diff_view.more_actions"))
        .w(rems(OVERFLOW_BUTTON_REMS))
        .flex_shrink_0()
        .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, cx| {
            // Clicking a menu item can clear the diff selection after the menu opens.
            let selection = state
                .as_ref()
                .and_then(WeakEntity::upgrade)
                .and_then(|state| state.read(cx).selected_lines());
            for &action in &hidden {
                let host = host.clone();
                let selection = selection.clone();
                menu = menu.item(PopupMenuItem::new(action.label()).on_click(
                    move |_, window, cx| {
                        host(
                            DiffPaneAction::Overflow {
                                action,
                                selection: selection.clone(),
                                version,
                            },
                            window,
                            cx,
                        );
                    },
                ));
            }
            menu
        })
}

fn render_diff_header(
    diff: &ActiveDiffView,
    measure: &Rc<RefCell<DiffHeaderMeasure>>,
    host: &(impl Fn(DiffPaneAction, &mut Window, &mut App) + Clone + 'static),
    title_drag: Option<AnyElement>,
    cx: &App,
) -> Div {
    let theme = cx.theme();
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
        let host = host.clone();
        buttons = buttons.child(diff_header_button(
            action.id(),
            action.label(),
            move |window, cx| host(DiffPaneAction::Inline(action), window, cx),
            cx,
        ));
    }
    if !hidden.is_empty() {
        buttons = buttons.child(render_diff_overflow_menu(
            hidden.to_vec(),
            diff,
            host.clone(),
        ));
    }
    let host = host.clone();
    let close = diff_header_button(
        "diff-close-btn",
        CLOSE_LABEL,
        move |window, cx| host(DiffPaneAction::Close, window, cx),
        cx,
    )
    .ml_1p5();

    div()
        .debug_selector(|| "diff-header".into())
        .relative()
        .flex()
        .flex_row()
        .items_center()
        .flex_1()
        .min_w(px(0.0))
        .h_full()
        .px_3()
        .child(render_diff_title(
            diff,
            scope,
            heading_text,
            muted_text,
            title_drag,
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
/// path is in the tooltip. `drag` lies above all of it and is as high as the header.
fn render_diff_title(
    diff: &ActiveDiffView,
    scope: DiffScope,
    heading_text: creso_kit::Hsla,
    muted_text: creso_kit::Hsla,
    drag: Option<AnyElement>,
) -> impl IntoElement {
    let title_prefix = if diff.image.is_some() {
        tr!("git.diff_view.image")
    } else if diff.commit_rev.is_some() {
        tr!("git.shared.commit")
    } else {
        tr!("git.diff_view.diff")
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
        .when_some(drag, |title, drag| title.relative().h_full().child(drag))
}

/// What the window adds to the header row of a diff.
pub struct DiffHeaderChrome {
    /// The start of the row in the top-left window corner: room for the traffic lights on macOS,
    /// elsewhere the app menu button.
    pub leading: Option<AnyElement>,
    /// Covers the title and the empty space after it, to move the window.
    pub title_drag: Option<AnyElement>,
    /// The end of the row in the top-right window corner: the window buttons.
    pub trailing: Option<AnyElement>,
}

impl std::fmt::Debug for DiffHeaderChrome {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DiffHeaderChrome").finish_non_exhaustive()
    }
}

/// Renders the header row and the diff below it.
pub fn render_diff_pane(
    diff: &ActiveDiffView,
    header_measure: &Rc<RefCell<DiffHeaderMeasure>>,
    chrome: DiffHeaderChrome,
    host: &(impl Fn(DiffPaneAction, &mut Window, &mut App) + Clone + 'static),
    cx: &App,
) -> Div {
    let muted_text = cx.theme().muted_foreground;
    let header = div()
        .flex()
        .flex_row()
        .flex_shrink_0()
        .h(px(HEADER_HEIGHT))
        .bg(cx.theme().sidebar)
        .border_b_1()
        .border_color(cx.theme().border)
        .children(chrome.leading)
        .child(render_diff_header(
            diff,
            header_measure,
            host,
            chrome.title_drag,
            cx,
        ))
        .children(chrome.trailing);
    let body = match (&diff.image, &diff.state) {
        (Some(image), _) => render_image_diff_body(image, cx),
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
                    .child(tr!("git.diff_view.no_diff_content")),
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

fn render_image_diff_body(image: &ActiveImageDiff, cx: &App) -> Div {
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
            .child(render_image_diff_side(
                tr!("git.diff_view.before"),
                old.clone(),
                border,
                muted,
            ))
            .child(div().w(px(1.0)).h_full().bg(border).flex_shrink_0())
            .child(render_image_diff_side(
                tr!("git.diff_view.after"),
                new.clone(),
                border,
                muted,
            )),
        (None, Some(new)) => {
            div()
                .flex()
                .flex_1()
                .min_h(px(0.0))
                .size_full()
                .child(render_image_diff_side(
                    tr!("git.diff_view.added"),
                    new.clone(),
                    border,
                    muted,
                ))
        }
        (Some(old), None) => {
            div()
                .flex()
                .flex_1()
                .min_h(px(0.0))
                .size_full()
                .child(render_image_diff_side(
                    tr!("git.diff_view.deleted"),
                    old.clone(),
                    border,
                    muted,
                ))
        }
        (None, None) => div()
            .flex()
            .flex_1()
            .min_h(px(0.0))
            .size_full()
            .items_center()
            .justify_center()
            .child(
                div()
                    .text_sm()
                    .text_color(muted)
                    .child(tr!("git.diff_view.no_image_content")),
            ),
    }
}

fn render_image_diff_side(
    label: &'static str,
    image: Arc<Image>,
    border: creso_kit::Hsla,
    muted: creso_kit::Hsla,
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
