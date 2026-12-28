// Modified for creso-kit; see kit/ORIGIN.md.
//! Readonly, virtualized patch display inspired by Diffs from Pierre.
//! Parse an externally supplied patch into [`DiffFile`]s, retain one
//! [`DiffState`] for all of them in the owner, and build [`Diff`] during rendering.
mod document;
mod parser;
#[cfg(test)]
mod parser_tests;
mod presentation;
mod selection;
mod state;

pub use document::{DiffFile, DiffFileStatus, DiffLinePosition, DiffLineRange, DiffSide};
pub use parser::DiffParseError;
pub use state::DiffState;

use std::{rc::Rc, sync::Arc};

use gpui::{
    AnyElement, App, Axis, ClipboardItem, Context, Div, Entity, Focusable as _, HighlightStyle,
    Hsla, InteractiveElement as _, IntoElement, KeyBinding, ListOffset, ListState, MouseButton,
    ParentElement as _, Pixels, RenderOnce, SharedString, Stateful,
    StatefulInteractiveElement as _, StyleRefinement, Styled, TextRun, Window, div, list, point,
    prelude::FluentBuilder as _, px,
};
use gpui_base::{A11yDisabledExt as _, TestSupportExt as _, TestTextExt as _};
use rust_i18n::t;

use crate::{
    ActiveTheme as _, IconName, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Copy, SelectAll},
    scroll::{ScrollableMask, Scrollbar},
    v_flex,
};
use actions::*;
use presentation::FilePresentation;
use selection::{CodeText, SelectionLayer};
use state::{DisplayRow, FoldExpansion, LayoutKey, SelectedLines};

// Private: bindings serve the focused code body only.
mod actions {
    gpui::actions!(
        diff,
        [
            ScrollUp,
            ScrollDown,
            ScrollLeft,
            ScrollRight,
            PageUp,
            PageDown,
            First,
            Last,
            ExtendUp,
            ExtendDown
        ]
    );
}

pub(crate) fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("up", ScrollUp, Some("Diff")),
        KeyBinding::new("down", ScrollDown, Some("Diff")),
        KeyBinding::new("left", ScrollLeft, Some("Diff")),
        KeyBinding::new("right", ScrollRight, Some("Diff")),
        KeyBinding::new("pageup", PageUp, Some("Diff")),
        KeyBinding::new("pagedown", PageDown, Some("Diff")),
        KeyBinding::new("home", First, Some("Diff")),
        KeyBinding::new("end", Last, Some("Diff")),
        KeyBinding::new("shift-up", ExtendUp, Some("Diff")),
        KeyBinding::new("shift-down", ExtendDown, Some("Diff")),
        KeyBinding::new(
            if cx.platform_info().is_mac() {
                "cmd-c"
            } else {
                "ctrl-c"
            },
            Copy,
            Some("Diff"),
        ),
        KeyBinding::new(
            if cx.platform_info().is_mac() {
                "cmd-a"
            } else {
                "ctrl-a"
            },
            SelectAll,
            Some("Diff"),
        ),
    ]);
}

/// How a [`Diff`] presents the two sides of each file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum DiffMode {
    /// The original and modified source side by side.
    Split,
    /// One column, with deleted lines before added lines.
    #[default]
    Unified,
}

/// A themed readonly code-review surface in split or unified mode.
///
/// All files of the supplied state share one virtualized list, each introduced
/// by its header. The component owns its scrolling, so give it a bounded
/// height. Long lines scroll horizontally.
#[derive(IntoElement)]
pub struct Diff {
    state: Entity<DiffState>,
    style: StyleRefinement,
    line_number: bool,
    syntax_highlight: bool,
    header_visible: bool,
}

impl Diff {
    pub fn new(state: &Entity<DiffState>) -> Self {
        Self {
            state: state.clone(),
            style: StyleRefinement::default(),
            line_number: true,
            syntax_highlight: true,
            header_visible: true,
        }
    }
    /// Shows the original and modified line-number lanes. Default is true.
    pub fn line_number(mut self, value: bool) -> Self {
        self.line_number = value;
        self
    }
    /// Emphasizes syntax once the state has prepared it. Default is true.
    pub fn syntax_highlight(mut self, value: bool) -> Self {
        self.syntax_highlight = value;
        self
    }
    /// Shows a header above each file. Default is true.
    pub fn header_visible(mut self, visible: bool) -> Self {
        self.header_visible = visible;
        self
    }
}
impl Styled for Diff {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Diff {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = self.state.clone();
        state.update(cx, |state, cx| render_diff(self, state, window, cx))
    }
}

fn render_diff(
    props: Diff,
    state: &mut DiffState,
    window: &mut Window,
    cx: &mut Context<DiffState>,
) -> AnyElement {
    state.set_window(window.window_handle().window_id());
    state.ensure_presentation(cx);
    let rem = window.rem_size();
    // The caller's `text_size` / `font_family` win over the theme's
    // monospace font, so a diff of prose can use a proportional face.
    let font_size = props
        .style
        .text
        .font_size
        .map(|size| size.to_pixels(rem))
        .unwrap_or_else(|| rem * (f32::from(cx.theme().mono_font_size) / 16.));
    let font_family = props
        .style
        .text
        .font_family
        .clone()
        .unwrap_or_else(|| cx.theme().mono_font_family.clone());
    let row_height = font_size * 1.6;
    let digits = state
        .files()
        .iter()
        .map(|file| file.line_number_digits())
        .max()
        .unwrap_or(1);
    let gutter_width = if props.line_number {
        font_size * 0.7 * digits as f32 + rem
    } else {
        px(0.)
    };
    let mode = state.mode();
    let layout = LayoutKey::new(rem, font_size, font_family.clone(), mode, props.line_number);
    if state.update_layout(layout, row_height) {
        let width = measure_code_width(
            state.files(),
            font_size,
            &font_family,
            gutter_width,
            mode,
            window,
            cx,
        );
        state.set_content_width(width);
    }
    let viewport_width = state.viewport().width;
    let (content_width, column_width, split_offset) = if mode == DiffMode::Split {
        let half = viewport_width / 2.;
        let overflow = (state.content_width() / 2. - half).max(px(0.));
        let offset = (-state.horizontal_scroll().offset().x)
            .max(px(0.))
            .min(overflow);
        (viewport_width + overflow, half, Some(offset))
    } else {
        let width = state.content_width().max(viewport_width);
        (width, width, None)
    };
    let code = Rc::new(CodePresentation {
        files: state.files().to_vec(),
        presentations: state.presentations().to_vec(),
        mode,
        content_width,
        column_width,
        split_offset,
        font_size,
        font_family: font_family.clone(),
        row_height,
        gutter_width,
        expansion_lines: state.expansion_lines(),
        line_number: props.line_number,
        syntax_highlight: props.syntax_highlight,
        header_visible: props.header_visible,
        selection: state.selection().clone(),
        selected: state.selected_span(),
        geometry: state.geometry().clone(),
        state: cx.entity(),
    });
    let rows = state.rows().clone();
    let scrollbar = state.list().clone();
    let horizontal = state.horizontal_scroll().clone();
    let has_rows = !rows.is_empty();
    // The header of the file whose content meets the viewport top stays
    // pinned over the list, so a long file keeps its name and controls in
    // view; the next file's header pushes it out.
    let pinned = (props.header_visible && has_rows)
        .then(|| {
            pinned_file(
                rows.as_slice(),
                state.header_rows(),
                scrollbar.logical_scroll_top(),
            )
        })
        .flatten()
        .map(|file| {
            let next_header = state.header_rows().get(file + 1).copied();
            let slide = pinned_slide(next_header, state.pinned_bar_height(), &scrollbar);
            let placement = HeaderPlacement::resolve(state, code.files[file].path());
            // The bar must be opaque over the rows it covers, with whatever
            // background the application gave the Diff itself.
            let background = props
                .style
                .background
                .clone()
                .unwrap_or_else(|| cx.theme().background.into());
            let entity = cx.entity();
            render_pinned_header(
                file,
                content_width,
                slide,
                placement,
                background,
                entity,
                &code,
                cx,
            )
        });
    let label = match state.files() {
        [file] => t!("Diff.Viewer", name = file.path().as_str()).to_string(),
        files => t!("Diff.ViewerFiles", count = files.len()).to_string(),
    };
    let body = div()
        .id("diff-body")
        .relative()
        .min_h_0()
        .min_w_0()
        .flex_1()
        .child(SelectionLayer::new(
            div()
                .id("diff-horizontal")
                .size_full()
                // Preserve offset tracking and clipping without GPUI's
                // single-axis wheel remapping. The sibling mask owns X input.
                .overflow_x_hidden()
                .track_scroll(&horizontal)
                .child({
                    gpui_base::ScrollBounce::new(
                        "diff-bounce",
                        &scrollbar,
                        list(scrollbar.clone(), move |ix, _, cx| {
                            let row = &rows[ix];
                            div()
                                .id(("diff-file", row.file()))
                                .w_full()
                                .child(render_row(row, code.clone(), cx))
                                .into_any_element()
                        })
                        .w(content_width)
                        .h_full(),
                    )
                })
                .children(pinned)
                .into_any_element(),
            scrollbar.clone(),
            horizontal.clone(),
            state.selection().clone(),
            state.geometry().clone(),
        ))
        .when(has_rows, |this| {
            this.child(
                ScrollableMask::new(Axis::Horizontal, &horizontal).id("diff-horizontal-wheel"),
            )
        })
        .when(has_rows, |this| {
            this.child(
                div()
                    .absolute()
                    .inset_0()
                    .child(Scrollbar::vertical(&scrollbar).viewport_from_layout()),
            )
            .child(Scrollbar::horizontal(&horizontal))
        })
        // A line-number drag may finish anywhere, including outside the body.
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|this, _, _, _| this.end_line_selection()),
        )
        .on_mouse_up_out(
            MouseButton::Left,
            cx.listener(|this, _, _, _| this.end_line_selection()),
        )
        .on_action(cx.listener(|this, _: &ScrollUp, window, cx| {
            if !body_focused(this, window, cx) {
                return;
            }
            this.list().scroll_by(-window.rem_size() * 1.5);
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &ScrollDown, window, cx| {
            if !body_focused(this, window, cx) {
                return;
            }
            this.list().scroll_by(window.rem_size() * 1.5);
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &ScrollLeft, window, cx| {
            if !body_focused(this, window, cx) {
                return;
            }
            let offset = this.horizontal_scroll().offset();
            this.horizontal_scroll()
                .set_offset(point(offset.x + window.rem_size() * 3., offset.y));
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &ScrollRight, window, cx| {
            if !body_focused(this, window, cx) {
                return;
            }
            let offset = this.horizontal_scroll().offset();
            this.horizontal_scroll()
                .set_offset(point(offset.x - window.rem_size() * 3., offset.y));
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &PageUp, window, cx| {
            if !body_focused(this, window, cx) {
                return;
            }
            this.list().scroll_by(-this.viewport().height * 0.9);
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &PageDown, window, cx| {
            if !body_focused(this, window, cx) {
                return;
            }
            this.list().scroll_by(this.viewport().height * 0.9);
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &First, window, cx| {
            if !body_focused(this, window, cx) {
                return;
            }
            this.list().scroll_to(ListOffset::default());
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &Last, window, cx| {
            if !body_focused(this, window, cx) {
                return;
            }
            this.list().scroll_to_end();
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &ExtendUp, window, cx| {
            if !body_focused(this, window, cx) {
                return;
            }
            this.keyboard_select(-1, true, window, cx)
        }))
        .on_action(cx.listener(|this, _: &ExtendDown, window, cx| {
            if !body_focused(this, window, cx) {
                return;
            }
            this.keyboard_select(1, true, window, cx)
        }))
        .on_action(cx.listener(|this, _: &SelectAll, window, cx| {
            if body_focused(this, window, cx) {
                this.select_all(window, cx);
            }
        }))
        .on_action(cx.listener(|this, _: &Copy, window, cx| {
            if !body_focused(this, window, cx) {
                return;
            }
            let text = this.selected_text(cx);
            if text.is_empty() {
                cx.propagate();
            } else {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
            }
        }))
        .child(
            gpui::canvas(
                {
                    let state = cx.entity();
                    let sticky = props.header_visible;
                    move |bounds, _, cx| {
                        state.update(cx, |state, cx| {
                            // Runs after the list's prepaint, which drops
                            // every row height when its width changes.
                            let rehinted = state.keep_row_height_hint();
                            // The estimate shapes the widest candidates only;
                            // grow to fit any wider line once it is painted.
                            let painted = code_width(
                                state.geometry().borrow().painted_width(),
                                gutter_width,
                                rem,
                                mode,
                            );
                            if state.record_paint(bounds.size, painted, sticky) || rehinted {
                                cx.notify();
                            }
                        });
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .size_full(),
        )
        .test_support()
        .key_context("Diff")
        .role(gpui::accesskit::Role::Document)
        .aria_label(label)
        .track_control_focus(&state.focus_handle(cx));
    v_flex()
        .id(("diff", cx.entity_id()))
        .size_full()
        .min_w_0()
        .min_h_0()
        .bg(cx.theme().background)
        .text_color(cx.theme().foreground)
        .text_sm()
        .border_1()
        .border_color(cx.theme().border)
        .child(body)
        .refine_style(&props.style)
        .into_any_element()
}

fn body_focused(state: &DiffState, window: &Window, cx: &mut Context<DiffState>) -> bool {
    if state.focus_handle(cx).is_focused(window) {
        true
    } else {
        cx.propagate();
        false
    }
}

struct CodePresentation {
    files: Vec<DiffFile>,
    presentations: Vec<Option<Arc<FilePresentation>>>,
    mode: DiffMode,
    content_width: Pixels,
    /// Each column in split mode; the whole width in unified mode.
    column_width: Pixels,
    split_offset: Option<Pixels>,
    font_size: Pixels,
    font_family: SharedString,
    row_height: Pixels,
    gutter_width: Pixels,
    expansion_lines: usize,
    line_number: bool,
    syntax_highlight: bool,
    header_visible: bool,
    selection: gpui_base::TextSelectionHandle,
    selected: Option<SelectedLines>,
    geometry: Rc<std::cell::RefCell<selection::SelectionGeometry>>,
    state: Entity<DiffState>,
}

impl CodePresentation {
    fn position(&self, file: usize, side: DiffSide, ix: usize) -> DiffLinePosition {
        let document = &self.files[file];
        DiffLinePosition::new(
            document.path().clone(),
            side,
            document.line_number(side, ix),
        )
    }

    fn is_selected(&self, file: usize, side: DiffSide, ix: usize) -> bool {
        self.selected
            .as_ref()
            .is_some_and(|selected| selected.contains(&self.files, file, side, ix))
    }
}

/// Total row width for code of `width` in the current mode.
fn code_width(width: Pixels, gutter_width: Pixels, rem: Pixels, mode: DiffMode) -> Pixels {
    if mode == DiffMode::Split {
        (width + gutter_width + rem * 2.) * 2.
    } else {
        width + gutter_width * 2. + rem * 2.
    }
}

/// Estimates content width from the lines widest in display cells, then
/// shapes those candidates with the code font for resolved geometry.
#[allow(clippy::too_many_arguments)]
fn measure_code_width(
    files: &[DiffFile],
    font_size: Pixels,
    family: &SharedString,
    gutter_width: Pixels,
    mode: DiffMode,
    window: &mut Window,
    cx: &App,
) -> Pixels {
    // Glyph widths vary within a font, so shape several candidates rather
    // than trusting the single widest by cell count.
    const CANDIDATES: usize = 8;
    let mut candidates: Vec<(usize, &SharedString)> = Vec::with_capacity(CANDIDATES + 1);
    for file in files {
        for side in [DiffSide::Original, DiffSide::Modified] {
            for line in file.lines(side) {
                let cells = unicode_width::UnicodeWidthStr::width(line.display().as_str());
                if candidates.len() == CANDIDATES
                    && candidates
                        .last()
                        .is_some_and(|(widest, _)| *widest >= cells)
                {
                    continue;
                }
                let ix = candidates.partition_point(|(widest, _)| *widest >= cells);
                candidates.insert(ix, (cells, line.display()));
                candidates.truncate(CANDIDATES);
            }
        }
    }
    let font = gpui::Font {
        family: family.clone(),
        ..Default::default()
    };
    let width = candidates
        .into_iter()
        .map(|(_, text)| {
            window
                .text_system()
                .shape_line(
                    text.clone(),
                    font_size,
                    &[TextRun {
                        len: text.len(),
                        font: font.clone(),
                        color: cx.theme().foreground,
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    }],
                    None,
                )
                .width
        })
        .fold(px(0.), Pixels::max);
    code_width(width, gutter_width, window.rem_size(), mode)
}

fn render_row(row: &DisplayRow, code: Rc<CodePresentation>, cx: &mut App) -> AnyElement {
    match row {
        DisplayRow::File(file) => render_file_header(*file, &code, cx),
        DisplayRow::Notice(file) => {
            let file = &code.files[*file];
            render_notice(file, cx)
        }
        DisplayRow::Hunk { file, hunk } => render_hunk_separator(*file, *hunk, &code, cx),
        DisplayRow::Fold { file, pairs } => render_fold(*file, pairs.clone(), &code, cx),
        DisplayRow::Code {
            file,
            original,
            modified,
            changed,
        } => {
            if code.mode == DiffMode::Split && !code.files[*file].is_single_column() {
                h_flex()
                    .items_stretch()
                    .w_full()
                    .when_some(code.split_offset, |this, offset| {
                        this.relative().left(offset)
                    })
                    .child(render_cell(
                        *file,
                        DiffSide::Original,
                        *original,
                        *modified,
                        *changed,
                        code.clone(),
                        cx,
                    ))
                    .child(render_cell(
                        *file,
                        DiffSide::Modified,
                        *modified,
                        *original,
                        *changed,
                        code,
                        cx,
                    ))
                    .into_any_element()
            } else {
                let (side, ix) = match (original, modified) {
                    (_, Some(modified)) => (DiffSide::Modified, *modified),
                    (Some(original), None) => (DiffSide::Original, *original),
                    (None, None) => unreachable!("a code row shows at least one side"),
                };
                render_unified_cell(*file, side, ix, (*original, *modified), *changed, code, cx)
            }
        }
    }
}

fn render_hunk_separator(
    file: usize,
    hunk: usize,
    code: &CodePresentation,
    cx: &App,
) -> AnyElement {
    let hunks = code.files[file].hunks();
    let row = h_flex()
        .w_full()
        .px_3()
        .bg(cx.theme().muted.opacity(0.35))
        .text_xs()
        .text_color(cx.theme().muted_foreground);
    row.h_6()
        .child(hunks[hunk].label().clone())
        .into_any_element()
}

fn render_fold(
    file: usize,
    pairs: std::ops::Range<usize>,
    code: &CodePresentation,
    cx: &App,
) -> AnyElement {
    let document = &code.files[file];
    // A fold bordering the hunk start has no source above it, and one
    // bordering the hunk end has none below; offer only the meaningful sides.
    let hunk = document
        .hunks()
        .iter()
        .find(|hunk| hunk.pairs().contains(&pairs.start))
        .map_or(0..document.pairs().len(), |hunk| hunk.pairs());
    let lines = code.expansion_lines;
    let partial = pairs.len() > lines;
    let expand = |id: (&'static str, usize), expansion: FoldExpansion| {
        let state = code.state.clone();
        let pairs = pairs.clone();
        Button::new(id)
            .ghost()
            .xsmall()
            .w_auto()
            .text_color(cx.theme().muted_foreground)
            .on_click(move |_, _, cx| {
                state.update(cx, |state, cx| {
                    state.expand_fold(file, pairs.clone(), expansion, cx)
                })
            })
    };
    h_flex()
        .w_full()
        .h_6()
        .px_2()
        .gap_1()
        .bg(cx.theme().muted.opacity(0.35))
        .when(partial && pairs.start > hunk.start, |this| {
            this.child(
                expand(("expand-down", pairs.start), FoldExpansion::Down)
                    .icon(IconName::ArrowDown)
                    .accessibility_label(t!("Diff.ExpandBelow", count = lines).to_string()),
            )
        })
        .when(partial && pairs.end < hunk.end, |this| {
            this.child(
                expand(("expand-up", pairs.start), FoldExpansion::Up)
                    .icon(IconName::ArrowUp)
                    .accessibility_label(t!("Diff.ExpandAbove", count = lines).to_string()),
            )
        })
        .child(
            expand(("expand", pairs.start), FoldExpansion::All)
                .icon(if partial {
                    IconName::ChevronsUpDown
                } else {
                    IconName::ChevronDown
                })
                .label(t!("Diff.UnchangedLines", count = pairs.len()).to_string())
                .accessibility_label(t!("Diff.ExpandLines", count = pairs.len()).to_string()),
        )
        .into_any_element()
}

fn render_file_header(file: usize, code: &CodePresentation, cx: &mut App) -> AnyElement {
    if !code.header_visible {
        return div().into_any_element();
    }
    let placement = HeaderPlacement::resolve(code.state.read(cx), code.files[file].path());
    // Only the row is observed; the pinned copy shares its id and would
    // make the header ambiguous to test queries.
    file_header_bar(file, code, placement, cx)
        .test_support()
        .into_any_element()
}

/// What the header bar reads from the diff state, resolved by the caller: the
/// bar renders both inside the list, where the state entity is readable, and
/// inside the state's own render pass, where reading the entity would panic.
#[derive(Clone, Copy)]
struct HeaderPlacement {
    /// Cancels the horizontal strip's offset so the bar stays in the viewport.
    pin: Pixels,
    viewport: Pixels,
    collapsed: bool,
}

impl HeaderPlacement {
    fn resolve(state: &DiffState, path: &str) -> Self {
        Self {
            pin: -state.horizontal_scroll().offset().x,
            viewport: state.viewport().width,
            collapsed: state.is_file_collapsed(path),
        }
    }
}

/// The file whose header is pinned over the viewport: the owner of the row at
/// the viewport top, once its own header row has scrolled out above it.
fn pinned_file(rows: &[DisplayRow], header_rows: &[usize], top: ListOffset) -> Option<usize> {
    let file = rows.get(top.item_ix)?.file();
    let header_ix = *header_rows.get(file)?;
    (top.item_ix > header_ix || top.offset_in_item > px(0.)).then_some(file)
}

/// How far the next file's header has pushed the pinned bar up and out. The
/// push spans the bar's own painted height; until a bar has been painted the pinned bar swaps without the slide.
fn pinned_slide(next_header: Option<usize>, bar: Option<Pixels>, list: &ListState) -> Pixels {
    let (Some(bounds), Some(bar)) = (next_header.and_then(|ix| list.bounds_for_item(ix)), bar)
    else {
        return px(0.);
    };
    let gap = bounds.top() - list.viewport_bounds().top();
    if gap < bar { gap - bar } else { px(0.) }
}

/// The pinned copy of `file`'s header bar.
#[allow(clippy::too_many_arguments)]
fn render_pinned_header(
    file: usize,
    strip_width: Pixels,
    slide: Pixels,
    placement: HeaderPlacement,
    background: gpui::Fill,
    state: Entity<DiffState>,
    code: &Rc<CodePresentation>,
    cx: &mut App,
) -> AnyElement {
    // The clip box spans the strip and hides the part the slide pushes above
    // the viewport; without it the bar would paint over whatever sits there.
    div()
        .id(("diff-pinned-header", file))
        .absolute()
        .top_0()
        .left_0()
        .w(strip_width)
        .overflow_hidden()
        .child(
            file_header_bar(file, code, placement, cx)
                .mt(slide)
                .bg(background)
                .child(
                    // The slide and the scroll clearance span the bar's
                    // painted height, which only the frame knows.
                    gpui::canvas(
                        move |bounds, _, cx| {
                            state.update(cx, |state, _| {
                                state.record_pinned_bar(bounds.size.height);
                            });
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .size_full(),
                ),
        )
        .into_any_element()
}

/// The header strip shared between a file's header row and its pinned copy.
fn file_header_bar(
    file: usize,
    code: &CodePresentation,
    placement: HeaderPlacement,
    cx: &mut App,
) -> Stateful<Div> {
    let document = &code.files[file];
    let foreground = cx.theme().muted_foreground;
    let border = cx.theme().border;
    let collapsed = placement.collapsed;
    let content = {
        let name: SharedString = match (document.original_path(), document.modified_path()) {
            (Some(old), Some(new)) if old != new => format!("{old} → {new}").into(),
            _ => document.path().clone(),
        };
        let status = match document.status() {
            DiffFileStatus::Added => Some(t!("Diff.AddedFile")),
            DiffFileStatus::Deleted => Some(t!("Diff.DeletedFile")),
            DiffFileStatus::Renamed => Some(t!("Diff.RenamedFile")),
            DiffFileStatus::Copied => Some(t!("Diff.CopiedFile")),
            _ => None,
        };
        // A file without rows (binary, metadata-only or empty) already
        // explains itself in its notice: `+0 −0` would only repeat that it
        // has no lines.
        let statistics = change_statistics(document);
        h_flex()
            .w_full()
            .min_w_0()
            .gap_2()
            .child(
                h_flex()
                    .min_w_0()
                    .flex_1()
                    .gap_2()
                    .child(div().min_w_0().truncate().font_medium().child(name)),
            )
            .when_some(statistics, |this, statistics| {
                this.child(
                    div()
                        .text_xs()
                        .text_color(foreground)
                        .child(statistics.clone())
                        .test_text(statistics),
                )
            })
            .when_some(status, |this, status| {
                this.child(
                    div()
                        .text_xs()
                        .text_color(foreground)
                        .child(status.to_string()),
                )
            })
            .into_any_element()
    };
    let state = code.state.clone();
    let name = document.path().clone();
    // The row lives inside the horizontally scrolled strip, but the header
    // must never leave the viewport: it takes
    // the viewport's width and cancels the strip's offset. Before the first
    // paint the viewport is unknown; the row's own width stands in.
    let pin = placement.pin;
    let viewport = placement.viewport;
    v_flex()
        .id("file-header")
        .map(|this| {
            if viewport > px(0.) {
                this.w(viewport).ml(pin)
            } else {
                this.w_full()
            }
        })
        .when(file > 0, |this| this.border_t_1())
        .border_b_1()
        .border_color(border)
        .child(
            h_flex()
                .w_full()
                .min_w_0()
                .pl_1()
                .pr_3()
                .py_1()
                .gap_1()
                .child(
                    Button::new("collapse-file")
                        .ghost()
                        .xsmall()
                        .icon(if collapsed {
                            IconName::ChevronRight
                        } else {
                            IconName::ChevronDown
                        })
                        .accessibility_label(
                            if collapsed {
                                t!("Diff.ExpandFile", name = name.as_str())
                            } else {
                                t!("Diff.CollapseFile", name = name.as_str())
                            }
                            .to_string(),
                        )
                        .on_click(move |_, _, cx| {
                            state.update(cx, |state, cx| state.toggle_file_collapsed(file, cx))
                        }),
                )
                .child(div().flex_1().min_w_0().child(content)),
        )
}

/// The change statistics shown in a file header, or `None` when there is
/// nothing to count: a file without rows, or one with a single column.
fn change_statistics(document: &DiffFile) -> Option<SharedString> {
    (!document.is_single_column() && !document.pairs().is_empty())
        .then(|| format!("+{} −{}", document.additions(), document.deletions()).into())
}

/// Summarizes a file without source rows: binary, metadata-only or empty.
fn render_notice(file: &DiffFile, cx: &App) -> AnyElement {
    let message = if !file.has_changes() {
        t!("Diff.NoChanges")
    } else if file.is_binary() {
        t!("Diff.BinaryChanges")
    } else if !file.extended_headers().is_empty() {
        t!("Diff.NoTextChanges")
    } else {
        t!("Diff.EmptyFile")
    };
    v_flex()
        .w_full()
        .px_3()
        .py_2()
        .gap_1()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .children(
            file.extended_headers()
                .iter()
                .cloned()
                .map(|line| div().child(line)),
        )
        .child(
            div()
                .text_sm()
                .test_text(message.to_string())
                .child(message.to_string()),
        )
        .into_any_element()
}

fn render_gutter(
    file: usize,
    side: DiffSide,
    ix: Option<usize>,
    code: &CodePresentation,
    cx: &App,
) -> AnyElement {
    div()
        .id(if side == DiffSide::Original {
            "old-gutter"
        } else {
            "new-gutter"
        })
        .flex_shrink_0()
        .w(code.gutter_width)
        .pr_1()
        .when_some(ix, |this, ix| {
            let position = code.position(file, side, ix);
            let down = code.state.clone();
            let moved = code.state.clone();
            let dragged = position.clone();
            // A plain hit target: line numbers need no button chrome or state.
            this.child(
                div()
                    .id(("line", ix))
                    .test_support()
                    .w_full()
                    .h(code.row_height)
                    .px_1()
                    .flex()
                    .items_center()
                    .justify_end()
                    .text_size(code.font_size)
                    .text_color(cx.theme().muted_foreground)
                    .hover(|this| this.text_color(cx.theme().foreground))
                    .role(gpui::accesskit::Role::Button)
                    .aria_label(
                        t!(
                            "Diff.SelectLine",
                            side = side_label(side),
                            line = position.line()
                        )
                        .to_string(),
                    )
                    .child(position.line().to_string())
                    .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                        down.update(cx, |state, cx| {
                            state.begin_line_selection(
                                position.clone(),
                                event.modifiers.shift,
                                window,
                                cx,
                            )
                        })
                    })
                    .on_mouse_move(move |event, _, cx| {
                        if event.pressed_button == Some(MouseButton::Left) {
                            moved.update(cx, |state, cx| {
                                state.drag_line_selection(dragged.clone(), cx)
                            })
                        }
                    }),
            )
        })
        .into_any_element()
}

fn side_label(side: DiffSide) -> std::borrow::Cow<'static, str> {
    if side == DiffSide::Original {
        t!("Diff.Original")
    } else {
        t!("Diff.Modified")
    }
}

#[allow(clippy::too_many_arguments)]
fn render_cell(
    file: usize,
    side: DiffSide,
    ix: Option<usize>,
    other_ix: Option<usize>,
    changed: bool,
    code: Rc<CodePresentation>,
    cx: &mut App,
) -> AnyElement {
    let cell = v_flex()
        .w(code.column_width)
        .min_w_0()
        .flex_shrink_0()
        .when(side == DiffSide::Original, |this| {
            this.border_r_1().border_color(cx.theme().border)
        })
        .when(ix.is_none(), |this| {
            this.bg(cx.theme().muted.opacity(0.3))
                .child(div().h(code.row_height))
        });
    let Some(ix) = ix else {
        return cell.into_any_element();
    };
    cell.id((
        if side == DiffSide::Original {
            "old"
        } else {
            "new"
        },
        ix,
    ))
    .child(code_line(
        file,
        side,
        ix,
        changed,
        code.clone(),
        [Some((side, Some(ix))), None],
        cx,
    ))
    .children(line_extras(file, side, ix, other_ix, changed, &code, cx))
    .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_unified_cell(
    file: usize,
    side: DiffSide,
    ix: usize,
    pair: (Option<usize>, Option<usize>),
    changed: bool,
    code: Rc<CodePresentation>,
    cx: &mut App,
) -> AnyElement {
    let (original, modified) = pair;
    let single_column = code.files[file].is_single_column();
    let counterpart = code.files[file].lines(side)[ix].counterpart();
    let extras = line_extras(file, side, ix, counterpart, changed, &code, cx);
    let gutters = if single_column {
        [Some((DiffSide::Modified, modified)), None]
    } else {
        [
            Some((DiffSide::Original, original)),
            Some((DiffSide::Modified, modified)),
        ]
    };
    v_flex()
        .w(if single_column {
            code.content_width
        } else {
            code.column_width
        })
        .id((
            if side == DiffSide::Original {
                "old"
            } else {
                "new"
            },
            ix,
        ))
        .child(code_line(
            file,
            side,
            ix,
            changed,
            code.clone(),
            gutters,
            cx,
        ))
        .children(extras)
        .into_any_element()
}

/// Syntax colors with inline-change and selection emphasis layered over them.
#[allow(clippy::too_many_arguments)]
fn line_highlights(
    file: usize,
    side: DiffSide,
    ix: usize,
    changed: bool,
    selected: bool,
    status: Hsla,
    code: &CodePresentation,
    cx: &App,
) -> Vec<(std::ops::Range<usize>, HighlightStyle)> {
    let line = &code.files[file].lines(side)[ix];
    let presentation = code.presentations.get(file).and_then(Option::as_ref);
    let mut highlights = match presentation {
        Some(presentation) if code.syntax_highlight => {
            presentation.syntax_highlights(line, side, ix, cx.theme().highlight_theme.as_ref())
        }
        _ => Vec::new(),
    };
    if changed && let Some(presentation) = presentation {
        highlights.extend(presentation.inline_changes(line, side, ix).map(|range| {
            (
                range,
                HighlightStyle {
                    background_color: Some(status.opacity(0.3)),
                    ..Default::default()
                },
            )
        }));
    }
    if selected {
        highlights.push((
            0..line.display().len(),
            HighlightStyle {
                background_color: Some(cx.theme().selection),
                ..Default::default()
            },
        ));
    }
    highlights
}

#[allow(clippy::too_many_arguments)]
fn code_line(
    file: usize,
    side: DiffSide,
    ix: usize,
    changed: bool,
    code: Rc<CodePresentation>,
    gutters: [Option<(DiffSide, Option<usize>)>; 2],
    cx: &mut App,
) -> AnyElement {
    let document = &code.files[file];
    let line = &document.lines(side)[ix];
    let status = if side == DiffSide::Original {
        cx.theme().danger
    } else {
        cx.theme().success
    };
    let selected = code.is_selected(file, side, ix)
        || (code.mode == DiffMode::Unified
            && !changed
            && gutters
                .iter()
                .flatten()
                .any(|(side, ix)| ix.is_some_and(|ix| code.is_selected(file, *side, ix))));
    let highlights = line_highlights(file, side, ix, changed, selected, status, &code, cx);
    // An unchanged Unified row shows one source line for both sides; follow
    // the side a text selection started on so its offsets stay consistent.
    let (text_side, text_ix) = if code.mode == DiffMode::Unified
        && !changed
        && let Some((selected_file, selected_side, _)) =
            selection::selected_source_range(&code.selection, cx)
        && selected_file == file
        && selected_side != side
        && let Some(other_ix) = line.counterpart()
    {
        (selected_side, other_ix)
    } else {
        (side, ix)
    };
    let position = code.position(file, text_side, text_ix);
    let source_line = &document.lines(text_side)[text_ix];
    // Long lines stay chunked to bound shaping and selection projection.
    let ranges = source_line.chunk_ranges();
    let split_offset = code
        .split_offset
        .filter(|_| code.mode == DiffMode::Split && !document.is_single_column());
    let text = div()
        .flex()
        .flex_row()
        .flex_shrink_0()
        .children(ranges.enumerate().map(|(chunk_ix, range)| {
            CodeText::new(
                ("code", chunk_ix).into(),
                document.clone(),
                file,
                text_side,
                text_ix,
                range,
                highlights.clone(),
                code.selection.clone(),
                code.geometry.clone(),
            )
        }));
    let indicator = div()
        .w_4()
        .flex_shrink_0()
        .text_color(if changed {
            status
        } else {
            cx.theme().muted_foreground
        })
        .child(match (changed, side) {
            (false, _) => " ",
            (true, DiffSide::Original) => "−",
            (true, DiffSide::Modified) => "+",
        });
    let source = div()
        .id("source")
        .test_support()
        .flex_shrink_0()
        .when_some(split_offset, |this, offset| this.relative().left(-offset))
        // A `Label` node is named by its value, not its label.
        .role(gpui::accesskit::Role::Label)
        .aria_value(source_line.text().clone())
        .aria_description(
            t!(
                if changed {
                    if side == DiffSide::Original {
                        "Diff.RemovedLine"
                    } else {
                        "Diff.AddedLine"
                    }
                } else {
                    "Diff.SourceLine"
                },
                side = side_label(text_side),
                line = position.line()
            )
            .to_string(),
        )
        .child(text);
    h_flex()
        .id("line-row")
        .group("diff-line")
        .relative()
        .w_full()
        .px_2()
        .h(code.row_height)
        .whitespace_nowrap()
        .font_family(code.font_family.clone())
        .text_size(code.font_size)
        .line_height(code.row_height)
        .when(changed, |this| this.bg(status.opacity(0.12)))
        .when(selected, |this| this.bg(cx.theme().selection))
        .when(code.line_number, |this| {
            this.children(
                gutters
                    .into_iter()
                    .flatten()
                    .map(|(side, ix)| render_gutter(file, side, ix, &code, cx)),
            )
        })
        .child(indicator)
        .map(|this| {
            if split_offset.is_some() {
                this.child(
                    div()
                        .flex()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .child(source),
                )
            } else {
                this.child(source)
            }
        })
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn line_extras(
    file: usize,
    side: DiffSide,
    ix: usize,
    other_ix: Option<usize>,
    changed: bool,
    code: &CodePresentation,
    cx: &mut App,
) -> Vec<AnyElement> {
    let mut extras = Vec::new();
    let document = &code.files[file];
    let line = &document.lines(side)[ix];
    let ending = &document.source(side)[line.content_end()..line.source().end];
    let ending_only = changed && has_line_ending_change(document, side, ix, other_ix);
    if ending.is_empty() || ending_only {
        let label = if ending.is_empty() {
            t!("Diff.NoNewline").to_string()
        } else {
            format!("\\ {}", if ending == "\r\n" { "CRLF" } else { "LF" })
        };
        extras.push(
            div()
                .h_6()
                .px_3()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(label)
                .into_any_element(),
        );
    }
    extras
}

fn has_line_ending_change(
    file: &DiffFile,
    side: DiffSide,
    ix: usize,
    counterpart: Option<usize>,
) -> bool {
    counterpart.is_some_and(|counterpart| {
        let other_side = side.other();
        let line = &file.lines(side)[ix];
        let other = &file.lines(other_side)[counterpart];
        line.text() == other.text()
            && file.source(side)[line.content_end()..line.source().end]
                != file.source(other_side)[other.content_end()..other.source().end]
    })
}

#[cfg(test)]
mod copy_tests;
#[cfg(test)]
mod header_tests;
#[cfg(test)]
mod newline_tests;
#[cfg(test)]
mod review_tests;
#[cfg(test)]
mod scroll_tests;
#[cfg(test)]
mod selection_tests;
#[cfg(test)]
mod tests;
