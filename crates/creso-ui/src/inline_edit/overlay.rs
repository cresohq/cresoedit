//! Draws an open inline edit over its editor's blank rows: the prompt field above the target and
//! the proposal's added lines below the removed ones.
//!
//! The rows come from the editor's layout of the same frame (this canvas is painted after the
//! editor), so the field and the added lines scroll with the text. Only rows the editor laid
//! out are drawn.

use std::rc::Rc;

use creso_core::DocumentId;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::input::EditorState;
use gpui_kit::{
    AnyElement, AnyView, App, AvailableSpace, Bounds, ContentMask, Entity, Hsla, IntoElement as _,
    ParentElement as _, Pixels, SharedString, StyleRefinement, Styled as _, Window, canvas, div,
    fill, point, px, size,
};

use super::Phase;
use super::diff::{AddedPlacement, BlockLayout};
use super::view::InlineEditView;
use crate::workspace::CresoWorkspace;
use crate::workspace::render_cx::RenderCx;

/// Space kept free for the editor's vertical scrollbar.
const SCROLLBAR_GAP: f32 = 14.0;
/// Narrowest prompt field, for very narrow panes.
const MIN_FIELD_WIDTH: f32 = 160.0;

/// Everything one frame of the overlay needs, taken from the workspace while the pane renders.
struct Overlay {
    editor: Entity<EditorState>,
    view: Entity<InlineEditView>,
    layout: BlockLayout,
    added: Option<Rc<[SharedString]>>,
    font_family: SharedString,
    font_size: Pixels,
    text_color: Hsla,
    added_background: Hsla,
}

/// Window positions of one frame.
struct Geometry {
    line_height: Pixels,
    /// The editor's visible area.
    viewport: Bounds<Pixels>,
    /// Left edge of the text, right of the gutter.
    text_left: Pixels,
    /// Where column 0 is drawn, after horizontal scrolling.
    column_zero: Pixels,
    /// Top of the blank rows above the target, if they are laid out.
    block_top: Option<Pixels>,
    /// Top of the added lines, if they are laid out.
    added_top: Option<Pixels>,
}

/// The elements placed for one frame.
struct Placed {
    viewport: Bounds<Pixels>,
    text_area: Bounds<Pixels>,
    field: Option<AnyElement>,
    added_background: Option<(Bounds<Pixels>, Hsla)>,
    added_text: Option<AnyElement>,
}

/// The overlay of `doc_id`'s inline edit, or `None` when none is open.
pub(crate) fn render_overlay(
    ws: &CresoWorkspace,
    doc_id: DocumentId,
    cx: &RenderCx<'_>,
) -> Option<AnyElement> {
    let slot = ws.editors.get(&doc_id)?;
    let inline = slot.inline_edit.as_ref()?;
    let rows = inline.rows.as_ref()?;
    let theme = cx.theme();
    let overlay = Overlay {
        editor: slot.state.clone(),
        view: inline.view.clone(),
        layout: rows.layout.clone(),
        added: match &inline.phase {
            Phase::Proposal(proposal) => Some(proposal.added.clone()),
            Phase::Prompt | Phase::Working { .. } => None,
        },
        font_family: ws.config.editor_font_family.clone().into(),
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
        let Geometry {
            line_height,
            viewport,
            text_left,
            column_zero,
            block_top,
            added_top,
        } = self.geometry(cx)?;
        let layout = &self.layout;
        let rows_px = |rows: usize| line_height * rows_to_f32(rows);
        let right = viewport.origin.x + viewport.size.width - px(SCROLLBAR_GAP);
        let text_area = Bounds::from_corners(
            point(text_left, viewport.origin.y),
            point(
                viewport.origin.x + viewport.size.width,
                viewport.origin.y + viewport.size.height,
            ),
        );

        let field = block_top.map(|top| {
            let width = (right - text_left).max(px(MIN_FIELD_WIDTH));
            let height = rows_px(layout.prompt_rows);
            let mut element = AnyView::from(self.view.clone())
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
                element.prepaint_at(point(text_left, top), window, cx);
            });
            element
        });

        let (added_background, added_text) = match (added_top, &self.added) {
            (Some(top), Some(lines)) => {
                let height = rows_px(lines.len());
                let background = Bounds::new(
                    point(viewport.origin.x, top),
                    size(viewport.size.width, height),
                );
                let mut element = self.added_lines(lines, line_height);
                window.with_content_mask(Some(ContentMask { bounds: text_area }), |window| {
                    element.layout_as_root(
                        size(AvailableSpace::MaxContent, AvailableSpace::Definite(height)),
                        window,
                        cx,
                    );
                    element.prepaint_at(point(column_zero, top), window, cx);
                });
                (Some((background, self.added_background)), Some(element))
            }
            _ => (None, None),
        };

        Some(Placed {
            viewport,
            text_area,
            field,
            added_background,
            added_text,
        })
    }

    /// Where the field and the added lines stand in this frame, from the editor's layout.
    fn geometry(&self, cx: &App) -> Option<Geometry> {
        let editor = self.editor.read(cx);
        let line_height = editor.line_height()?;
        let viewport = editor.input_bounds();
        let text_left = viewport.origin.x + editor.text_origin_offset()?;
        let layout = &self.layout;
        let rows_px = |rows: usize| line_height * rows_to_f32(rows);
        let above_rows = layout.prompt_rows
            + match layout.added {
                AddedPlacement::BelowPrompt => layout.added_rows,
                AddedPlacement::BelowRow(_) => 0,
            };
        let block_top = editor
            .row_bounds(layout.first_row)
            .map(|row| row.origin.y - rows_px(above_rows))
            .or_else(|| {
                let above = layout.first_row.checked_sub(1)?;
                editor
                    .row_bounds(above)
                    .map(|row| row.origin.y + row.size.height)
            });
        let added_rows = self.added.as_ref().map_or(0, |lines| lines.len());
        let added_top = match layout.added {
            _ if added_rows == 0 => None,
            AddedPlacement::BelowPrompt => block_top.map(|top| top + rows_px(layout.prompt_rows)),
            AddedPlacement::BelowRow(row) => editor
                .row_bounds(row)
                .map(|bounds| bounds.origin.y + bounds.size.height)
                .or_else(|| {
                    editor
                        .row_bounds(row + 1)
                        .map(|bounds| bounds.origin.y - rows_px(added_rows))
                }),
        };
        Some(Geometry {
            line_height,
            viewport,
            text_left,
            column_zero: text_left + editor.scroll_offset().x,
            block_top,
            added_top,
        })
    }

    fn added_lines(&self, lines: &[SharedString], line_height: Pixels) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .font_family(self.font_family.clone())
            .text_size(self.font_size)
            .line_height(line_height)
            .text_color(self.text_color)
            .children(
                lines
                    .iter()
                    .map(|line| div().h(line_height).whitespace_nowrap().child(line.clone())),
            )
            .into_any_element()
    }
}

impl Placed {
    fn paint(self, window: &mut Window, cx: &mut App) {
        let Self {
            viewport,
            text_area,
            field,
            added_background,
            added_text,
        } = self;
        window.with_content_mask(Some(ContentMask { bounds: viewport }), |window| {
            if let Some((bounds, color)) = added_background {
                window.paint_quad(fill(bounds, color));
            }
        });
        if let Some(mut text) = added_text {
            window.with_content_mask(Some(ContentMask { bounds: text_area }), |window| {
                text.paint(window, cx);
            });
        }
        if let Some(mut field) = field {
            window.with_content_mask(Some(ContentMask { bounds: viewport }), |window| {
                field.paint(window, cx);
            });
        }
    }
}

/// A row count as a pixel factor; counts stay far below `f32`'s exact integer range.
#[expect(
    clippy::cast_precision_loss,
    reason = "row counts are small, far below 2^24"
)]
const fn rows_to_f32(rows: usize) -> f32 {
    rows as f32
}
