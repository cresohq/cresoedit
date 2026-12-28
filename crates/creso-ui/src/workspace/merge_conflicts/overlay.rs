//! Draws the conflict bars and the proposed lines into the editor's blank rows.
//!
//! Like the inline edit, the canvas is painted after the editor and takes the rows from its
//! layout of the same frame. Only what stands in the visible rows is laid out.

use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

use creso_core::DocumentId;
use creso_kit::component::ActiveTheme as _;
use creso_kit::component::input::EditorState;
use creso_kit::{
    AnyElement, AnyView, App, AvailableSpace, Bounds, ContentMask, Entity, Hsla, IntoElement as _,
    ParentElement as _, Pixels, SharedString, StyleRefinement, Styled as _, WeakEntity, Window,
    canvas, div, fill, point, px, size,
};

use super::Metrics;
use super::bar::ConflictBar;
use crate::workspace::CresoWorkspace;
use crate::workspace::editor_spacers::EditorSpacers;
use crate::workspace::render_cx::RenderCx;

/// Space kept free for the editor's vertical scrollbar.
const SCROLLBAR_GAP: f32 = 14.0;
/// Below this width (before UI scaling) the buttons use short labels.
const FULL_LABELS_WIDTH: f32 = 460.0;

/// One block as the overlay draws it, in buffer rows.
#[derive(Clone)]
pub(super) struct DrawnBlock {
    pub(super) first_row: usize,
    pub(super) last_row: usize,
    pub(super) bar_rows: usize,
    pub(super) bar: Entity<ConflictBar>,
    /// The lines of a proposal, below the block.
    pub(super) added: Option<Rc<[SharedString]>>,
}

impl PartialEq for DrawnBlock {
    fn eq(&self, other: &Self) -> bool {
        self.first_row == other.first_row
            && self.last_row == other.last_row
            && self.bar_rows == other.bar_rows
            && self.bar == other.bar
            && match (&self.added, &other.added) {
                (Some(a), Some(b)) => Rc::ptr_eq(a, b),
                (a, b) => a.is_none() && b.is_none(),
            }
    }
}

/// Everything one frame needs, taken from the workspace while the pane renders.
struct Overlay {
    workspace: WeakEntity<CresoWorkspace>,
    doc_id: DocumentId,
    /// What the blank rows were counted for.
    metrics: Metrics,
    editor: Entity<EditorState>,
    spacers: EditorSpacers,
    blocks: Rc<[DrawnBlock]>,
    narrow: Rc<Cell<bool>>,
    ui_scale: f32,
    font_family: SharedString,
    font_size: Pixels,
    text_color: Hsla,
    added_background: Hsla,
}

/// Window positions of one frame.
struct Geometry {
    line_height: Pixels,
    /// The editor's visible area below its sticky lines.
    viewport: Bounds<Pixels>,
    /// Left edge of the text, right of the gutter.
    text_left: Pixels,
    /// Where column 0 is drawn, after horizontal scrolling.
    column_zero: Pixels,
}

/// The visible part of a proposal.
struct AddedLines {
    background: Bounds<Pixels>,
    text: AnyElement,
}

struct Placed {
    viewport: Bounds<Pixels>,
    text_area: Bounds<Pixels>,
    added_background: Hsla,
    bars: Vec<AnyElement>,
    added: Vec<AddedLines>,
}

/// The overlay for the conflicts of `doc_id`, or `None` when it has none.
pub(crate) fn render_overlay(
    ws: &CresoWorkspace,
    doc_id: DocumentId,
    cx: &RenderCx<'_>,
) -> Option<AnyElement> {
    let slot = ws.editors.get(&doc_id)?;
    let conflicts = slot.conflicts.as_ref()?;
    if conflicts.drawn.is_empty() {
        return None;
    }
    let theme = cx.theme();
    let overlay = Overlay {
        workspace: conflicts.workspace.clone(),
        doc_id,
        metrics: conflicts.metrics,
        editor: slot.state.clone(),
        spacers: slot.spacers.clone(),
        blocks: conflicts.drawn.clone(),
        narrow: conflicts.narrow.clone(),
        ui_scale: ws.config.ui_scale,
        font_family: theme.mono_font_family.clone(),
        font_size: px(ws.config.font_size * ws.config.ui_scale),
        text_color: theme.foreground,
        added_background: theme.success.opacity(0.18),
    };
    Some(
        canvas(
            move |_, window, cx| overlay.place(window, cx),
            |_, placed, window, cx| {
                if let Some(placed) = placed {
                    placed.paint(window, cx);
                }
            },
        )
        .absolute()
        .inset_0()
        .into_any_element(),
    )
}

impl Overlay {
    fn place(self, window: &mut Window, cx: &mut App) -> Option<Placed> {
        let geometry = self.geometry(cx)?;
        let metrics = Metrics {
            line_height: geometry.line_height.into(),
            ui_scale: self.ui_scale,
        };
        if metrics != self.metrics {
            let (workspace, doc_id) = (self.workspace.clone(), self.doc_id);
            cx.defer(move |cx| {
                let _ = workspace.update(cx, |ws, cx| super::resized(ws, doc_id, cx));
            });
        }
        let rows = self.editor.read(cx).visible_row_range()?;
        let viewport = geometry.viewport;
        let text_area = Bounds::from_corners(
            point(geometry.text_left, viewport.top()),
            point(viewport.right(), viewport.bottom()),
        );
        let mut placed = Placed {
            viewport,
            text_area,
            added_background: self.added_background,
            bars: Vec::new(),
            added: Vec::new(),
        };
        for block in visible_blocks(&self.blocks, &rows) {
            let (bar_top, added_top) = self.block_tops(block, geometry.line_height, cx);
            if let Some(top) = bar_top {
                placed
                    .bars
                    .extend(self.place_bar(block, top, &geometry, window, cx));
            }
            if let (Some(top), Some(lines)) = (added_top, &block.added) {
                placed
                    .added
                    .extend(self.place_added(lines, top, &geometry, text_area, window, cx));
            }
        }
        Some(placed)
    }

    fn geometry(&self, cx: &App) -> Option<Geometry> {
        let editor = self.editor.read(cx);
        let line_height = editor.line_height()?;
        let bounds = editor.input_bounds();
        let sticky = line_height * rows_to_f32(editor.sticky_line_count());
        let text_left = bounds.left() + editor.text_origin_offset()?;
        Some(Geometry {
            line_height,
            viewport: Bounds::from_corners(
                point(bounds.left(), (bounds.top() + sticky).min(bounds.bottom())),
                point(bounds.right(), bounds.bottom()),
            ),
            text_left,
            column_zero: text_left + editor.scroll_offset().x,
        })
    }

    /// Top of the bar above the block and of the proposal below it, where laid out.
    fn block_tops(
        &self,
        block: &DrawnBlock,
        line_height: Pixels,
        cx: &App,
    ) -> (Option<Pixels>, Option<Pixels>) {
        let editor = self.editor.read(cx);
        // An inline edit at the same line stands between the line and these rows.
        let bar = editor.row_bounds(block.first_row).map(|row| {
            let between = self.spacers.inline_edit_rows(block.first_row, true);
            row.top() - line_height * rows_to_f32(block.bar_rows + between)
        });
        let added = editor.row_bounds(block.last_row).map(|row| {
            let between = self.spacers.inline_edit_rows(block.last_row, false);
            row.bottom() + line_height * rows_to_f32(between)
        });
        (bar, added)
    }

    fn place_bar(
        &self,
        block: &DrawnBlock,
        top: Pixels,
        geometry: &Geometry,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let viewport = geometry.viewport;
        let height = geometry.line_height * rows_to_f32(block.bar_rows);
        if top >= viewport.bottom() || top + height <= viewport.top() {
            return None;
        }
        let width = viewport.right() - px(SCROLLBAR_GAP) - geometry.text_left;
        if width <= px(0.0) {
            return None;
        }
        // The bar is drawn again whenever its size changes, so it sees the new value.
        self.narrow
            .set(width < px(FULL_LABELS_WIDTH * self.ui_scale));
        let mut element = AnyView::from(block.bar.clone())
            .cached(StyleRefinement::default().w(width).h(height))
            .into_any_element();
        window.with_content_mask(Some(ContentMask { bounds: viewport }), |window| {
            element.layout_as_root(
                size(
                    AvailableSpace::Definite(width),
                    AvailableSpace::Definite(height),
                ),
                window,
                cx,
            );
            element.prepaint_at(point(geometry.text_left, top), window, cx);
        });
        Some(element)
    }

    fn place_added(
        &self,
        lines: &[SharedString],
        top: Pixels,
        geometry: &Geometry,
        text_area: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AddedLines> {
        let viewport = geometry.viewport;
        let line_height = geometry.line_height;
        let visible = visible_lines(
            lines.len(),
            f32::from(viewport.top() - top),
            f32::from(viewport.bottom() - top),
            f32::from(line_height),
        );
        let top = top + line_height * rows_to_f32(visible.start);
        let shown = lines.get(visible)?;
        if shown.is_empty() {
            return None;
        }
        let height = line_height * rows_to_f32(shown.len());
        let mut text = div()
            .flex()
            .flex_col()
            .font_family(self.font_family.clone())
            .text_size(self.font_size)
            .line_height(line_height)
            .text_color(self.text_color)
            .children(
                shown
                    .iter()
                    .map(|line| div().h(line_height).whitespace_nowrap().child(line.clone())),
            )
            .into_any_element();
        window.with_content_mask(Some(ContentMask { bounds: text_area }), |window| {
            text.layout_as_root(
                size(AvailableSpace::MaxContent, AvailableSpace::Definite(height)),
                window,
                cx,
            );
            text.prepaint_at(point(geometry.column_zero, top), window, cx);
        });
        Some(AddedLines {
            background: Bounds::new(
                point(viewport.left(), top),
                size(viewport.size.width, height),
            ),
            text,
        })
    }
}

impl Placed {
    fn paint(self, window: &mut Window, cx: &mut App) {
        let Self {
            viewport,
            text_area,
            added_background,
            bars,
            added,
        } = self;
        for AddedLines {
            background,
            mut text,
        } in added
        {
            window.with_content_mask(Some(ContentMask { bounds: viewport }), |window| {
                window.paint_quad(fill(background, added_background));
            });
            window.with_content_mask(Some(ContentMask { bounds: text_area }), |window| {
                text.paint(window, cx);
            });
        }
        window.with_content_mask(Some(ContentMask { bounds: viewport }), |window| {
            for mut bar in bars {
                bar.paint(window, cx);
            }
        });
    }
}

/// The blocks that reach into the laid out rows. `blocks` are in row order and do not overlap.
fn visible_blocks<'a>(
    blocks: &'a [DrawnBlock],
    rows: &Range<usize>,
) -> impl Iterator<Item = &'a DrawnBlock> {
    let first = blocks.partition_point(|block| block.last_row < rows.start);
    let end = rows.end;
    blocks
        .iter()
        .skip(first)
        .take_while(move |block| block.first_row <= end)
}

/// Which of `count` lines of height `line_height` reach into `top..bottom`, both measured from
/// the top of the first line.
fn visible_lines(count: usize, top: f32, bottom: f32, line_height: f32) -> Range<usize> {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to zero or more; a too large value saturates"
    )]
    let line = |y: f32| y.max(0.0) as usize;
    let line_height = line_height.max(1.0);
    let end = line((bottom / line_height).ceil()).min(count);
    line((top / line_height).floor()).min(end)..end
}

/// A row count as a pixel factor; counts stay far below `f32`'s exact integer range.
#[expect(
    clippy::cast_precision_loss,
    reason = "row counts are small, far below 2^24"
)]
const fn rows_to_f32(rows: usize) -> f32 {
    rows as f32
}

#[cfg(test)]
mod tests {
    use super::visible_lines;

    #[test]
    fn only_lines_in_view_are_laid_out() {
        assert_eq!(visible_lines(10, -50.0, 100.0, 20.0), 0..5);
        assert_eq!(visible_lines(10, 30.0, 70.0, 20.0), 1..4);
        assert_eq!(visible_lines(10, 150.0, 900.0, 20.0), 7..10);
        // Above and below the view.
        assert!(visible_lines(10, 300.0, 900.0, 20.0).is_empty());
        assert!(visible_lines(10, -900.0, -300.0, 20.0).is_empty());
        assert!(visible_lines(0, 0.0, 100.0, 20.0).is_empty());
    }
}
