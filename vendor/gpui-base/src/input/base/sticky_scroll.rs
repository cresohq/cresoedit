//! CresoEdit patch: sticky scroll.
//!
//! The application decides which lines to pin through a [`StickyScrollProvider`]; the editor
//! asks it once per frame with the rows at the top of the viewport, then shapes and paints the
//! pinned lines over the text like ordinary rows (syntax colors, line numbers). Without a
//! provider (the default) none of this runs.

use std::{fmt, ops::Range, rc::Rc};

use gpui::{
    App, Bounds, ContentMask, CursorStyle, Entity, Hitbox, HitboxBehavior, Hsla, MouseButton,
    MouseDownEvent, Pixels, Point, ShapedLine, SharedString, TextAlign, TextRun, TextStyle, Window,
    fill, point, px, size,
};
use smallvec::SmallVec;

use super::{
    EditorLineNumberRenderer, FoldRange, InputBaseState, InputModeKind, RopeExt as _,
    tab_stops::{expand_tabs, tab_stop_width},
};

/// Longest prefix of a pinned line that is shaped, in bytes.
const MAX_STICKY_LINE_BYTES: usize = 1_000;

/// What changes the pins for a given top row. Equal keys mean equal
/// [`StickyScrollQuery::scopes`] and [`StickyScrollQuery::rows`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StickyScrollKey {
    /// Display row at the top of the viewport.
    pub top_row: usize,
    /// [`crate::input::DisplayMap::version`].
    pub display_map_version: usize,
    /// Changes whenever the fold candidates are replaced or updated.
    pub scopes_version: usize,
    /// Changes with every edit.
    pub document_revision: u64,
}

/// The viewport, as given to a [`StickyScrollProvider`].
#[derive(Debug)]
pub struct StickyScrollQuery<'a> {
    /// The highlighter's fold candidates, sorted by start line.
    pub scopes: &'a [FoldRange],
    /// The buffer line in each display row, from the row at the top of the
    /// viewport: `max_lines + 2` rows, fewer at the end of the document.
    pub rows: &'a [usize],
    /// How much of the top row is scrolled out of view, `0.0..1.0`.
    pub scroll_fraction: f32,
    /// Identifies `scopes` and `rows`, so the provider can keep its answer.
    pub key: StickyScrollKey,
}

/// A line to pin.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StickyLine {
    /// Buffer line to show.
    pub line: usize,
    /// Its top, in rows from the top of the viewport.
    pub top: f32,
}

/// Computes the pinned lines, outermost first.
pub type StickyScrollProvider = Rc<dyn Fn(&StickyScrollQuery<'_>) -> Vec<StickyLine>>;

/// Sticky scroll settings for an editor.
#[derive(Clone)]
pub struct StickyScroll {
    max_lines: usize,
    provider: StickyScrollProvider,
}

impl StickyScroll {
    /// Pins at most `max_lines` lines chosen by `provider`.
    pub fn new(max_lines: usize, provider: StickyScrollProvider) -> Self {
        Self {
            max_lines,
            provider,
        }
    }

    /// Most lines pinned at once.
    pub fn max_lines(&self) -> usize {
        self.max_lines
    }

    /// What chooses the pinned lines.
    pub fn provider(&self) -> &StickyScrollProvider {
        &self.provider
    }
}

impl fmt::Debug for StickyScroll {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StickyScroll")
            .field("max_lines", &self.max_lines)
            .finish_non_exhaustive()
    }
}

/// A pinned line where it was last painted, for clicks.
#[derive(Debug, Clone, Copy)]
pub(crate) struct StickyHit {
    bounds: Bounds<Pixels>,
    line: usize,
    slot: usize,
}

/// One shaped pinned line.
struct StickyRow {
    line: usize,
    /// Top, relative to the top of the viewport.
    top: Pixels,
    text: ShapedLine,
    number: Option<ShapedLine>,
}

/// The pinned lines of one frame.
pub(crate) struct StickyScrollLayout {
    rows: SmallVec<[StickyRow; 4]>,
    hitbox: Hitbox,
}

/// The geometry [`StickyScrollLayout::paint`] needs from the editor element.
pub(crate) struct StickyPaintFrame<'a> {
    pub(crate) viewport: Bounds<Pixels>,
    pub(crate) text_x: Pixels,
    pub(crate) gutter: Bounds<Pixels>,
    pub(crate) line_number_x: &'a dyn Fn(Pixels) -> Pixels,
    pub(crate) line_number_baseline_offset: Pixels,
    pub(crate) text_mask: Option<ContentMask<Pixels>>,
    pub(crate) background: Hsla,
    pub(crate) gutter_background: Hsla,
    pub(crate) separator: Hsla,
}

impl<M: InputModeKind> InputBaseState<M> {
    /// CresoEdit patch: pin the first lines of the scopes around the top
    /// visible line, chosen by `sticky_scroll`'s provider. `None` turns it off.
    pub fn set_sticky_scroll(
        &mut self,
        sticky_scroll: Option<StickyScroll>,
        cx: &mut gpui::Context<Self>,
    ) {
        self.sticky_scroll = sticky_scroll;
        self.sticky_hits.clear();
        cx.notify();
    }

    /// CresoEdit patch: the sticky scroll set with [`Self::set_sticky_scroll`].
    pub fn sticky_scroll(&self) -> Option<&StickyScroll> {
        self.sticky_scroll.as_ref()
    }

    /// CresoEdit patch: how many lines sticky scroll pinned in the last frame.
    pub fn sticky_line_count(&self) -> usize {
        self.sticky_hits.len()
    }

    /// CresoEdit patch: the buffer line of the pinned line at `position`, as
    /// painted in the last frame. A press there moves the caret to that line.
    pub fn sticky_line_at(&self, position: Point<Pixels>) -> Option<usize> {
        self.sticky_hits
            .iter()
            .find(|hit| hit.bounds.contains(&position))
            .map(|hit| hit.line)
    }

    /// Handles a press on a pinned line: the caret moves to it, and it is
    /// scrolled to just below the pins that stay above it.
    pub(crate) fn click_sticky_line(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) -> bool {
        // Outermost first: an outer pin is painted over an inner one sliding under it.
        let Some(hit) = self
            .sticky_hits
            .iter()
            .find(|hit| hit.bounds.contains(&position))
            .copied()
        else {
            return false;
        };
        if self.disabled {
            return true;
        }
        let Some(line_height) = self.last_layout.as_ref().map(|layout| layout.line_height) else {
            return false;
        };
        let row = self
            .display_map
            .buffer_line_to_display_row_range(hit.line)
            .map_or(0, |rows| rows.start);
        let line = u32::try_from(hit.line).unwrap_or(u32::MAX);
        self.undo_manager.break_transaction_coalescing();
        M::clear_inline_completion(self, cx);
        // The pins below the clicked one belong to scopes that start after it.
        self.sticky_hits.truncate(hit.slot);
        self.set_cursor_position(crate::input::Position::new(line, 0), window, cx);
        let top_row = row.saturating_sub(hit.slot) as f64;
        self.set_scroll_y_f64(-top_row * f64::from(f32::from(line_height)), cx);
        true
    }

    /// Asks the provider for this frame's pins. Called by prepaint.
    fn sticky_lines(&self, scroll_y: f64, line_height: Pixels) -> Vec<StickyLine> {
        let Some(sticky) = self.sticky_scroll.as_ref() else {
            return Vec::new();
        };
        let scopes = self.display_map.fold_candidates();
        let row_count = self.display_map.display_row_count();
        if scopes.is_empty() || row_count == 0 || sticky.max_lines == 0 {
            return Vec::new();
        }
        let line_height = f64::from(f32::from(line_height));
        if line_height <= 0.0 {
            return Vec::new();
        }
        let viewport_top = (-scroll_y).max(0.0) / line_height;
        let top_row = (viewport_top.floor() as usize).min(row_count - 1);
        let scroll_fraction = (viewport_top - top_row as f64).clamp(0.0, 1.0) as f32;
        let rows: SmallVec<[usize; 12]> = (top_row..row_count)
            .take(sticky.max_lines + 2)
            .map(|row| self.display_map.display_row_to_buffer_line(row))
            .collect();
        let query = StickyScrollQuery {
            scopes,
            rows: &rows,
            scroll_fraction,
            key: StickyScrollKey {
                top_row,
                display_map_version: self.display_map.version(),
                scopes_version: self.display_map.fold_candidates_version(),
                document_revision: self.document_revision,
            },
        };
        let mut lines = (sticky.provider)(&query);
        lines.truncate(sticky.max_lines);
        lines
    }

    /// The highlighted runs of `range`, a line's bytes, covering it exactly.
    fn sticky_runs(&self, range: &Range<usize>, style: &TextStyle) -> Vec<TextRun> {
        let base = style.to_run(range.len());
        let Some(highlighter) = self.mode.highlighter() else {
            return vec![base];
        };
        let highlighter = highlighter.borrow();
        let Some(highlighter) = highlighter.as_ref() else {
            return vec![base];
        };
        let styles = highlighter.styles(range, self.editor_style.highlight_styles.as_ref());
        let mut runs = Vec::with_capacity(styles.len() + 1);
        let mut at = range.start;
        for (styled, highlight) in styles {
            let start = styled.start.max(at);
            let end = styled.end.min(range.end);
            if end <= start {
                continue;
            }
            if start > at {
                runs.push(style.to_run(start - at));
            }
            runs.push(style.clone().highlight(highlight).to_run(end - start));
            at = end;
        }
        if at < range.end {
            runs.push(style.to_run(range.end - at));
        }
        runs
    }
}

/// Lays out this frame's pinned lines, `None` when there are none.
pub(crate) fn layout_sticky_scroll<M: InputModeKind, R: EditorLineNumberRenderer>(
    state: &InputBaseState<M>,
    line_number_renderer: &R,
    viewport: Bounds<Pixels>,
    scroll_y: f64,
    line_height: Pixels,
    text_style: &TextStyle,
    window: &mut Window,
    cx: &App,
) -> Option<StickyScrollLayout> {
    let lines = state.sticky_lines(scroll_y, line_height);
    if lines.is_empty() {
        return None;
    }
    let font_size = text_style.font_size.to_pixels(window.rem_size());
    let tab_stop = tab_stop_width(
        window.text_system(),
        &text_style.font(),
        font_size,
        state.mode.tab_size().tab_size,
    );
    let mut number_style = text_style.clone();
    number_style.color = state.editor_style.muted_foreground;
    let text = &state.text;
    let rows = lines
        .iter()
        .filter(|pin| pin.line < text.lines_len())
        .map(|pin| {
            let start = text.line_start_offset(pin.line);
            let line = text.slice_line(pin.line);
            let mut len = line.len().min(MAX_STICKY_LINE_BYTES);
            while len > 0 && !line.is_char_boundary(len) {
                len -= 1;
            }
            let content: SharedString = line.slice(..len).to_string().into();
            let runs = state.sticky_runs(&(start..start + len), text_style);
            let mut shaped = window
                .text_system()
                .shape_line(content, font_size, &runs, None);
            expand_tabs(&mut shaped, tab_stop);
            let number = state.mode.line_number().then(|| {
                line_number_renderer.shape_line_number(
                    pin.line + 1,
                    false,
                    &number_style,
                    window,
                    cx,
                )
            });
            StickyRow {
                line: pin.line,
                top: line_height * pin.top,
                text: shaped,
                number,
            }
        })
        .collect::<SmallVec<[StickyRow; 4]>>();
    let bottom = rows
        .iter()
        .map(|row| row.top + line_height)
        .fold(px(0.), Pixels::max)
        .min(viewport.size.height);
    if bottom <= px(0.) {
        return None;
    }
    let area = Bounds::new(viewport.origin, size(viewport.size.width, bottom));
    // Presses on the pins must not reach fold icons, placeholders, or tokens
    // under them; the wheel still scrolls the editor.
    let hitbox = window.insert_hitbox(area, HitboxBehavior::BlockMouseExceptScroll);
    Some(StickyScrollLayout { rows, hitbox })
}

impl StickyScrollLayout {
    /// Where each line lies in the window, outermost first.
    pub(crate) fn hits(&self, viewport: Bounds<Pixels>, line_height: Pixels) -> Vec<StickyHit> {
        self.rows
            .iter()
            .enumerate()
            .map(|(slot, row)| StickyHit {
                bounds: Bounds::new(
                    point(viewport.origin.x, viewport.origin.y + row.top),
                    size(viewport.size.width, line_height),
                ),
                line: row.line,
                slot,
            })
            .collect()
    }

    /// Paints the pinned lines over the text, outermost on top.
    pub(crate) fn paint<M: InputModeKind>(
        &self,
        state: &Entity<InputBaseState<M>>,
        frame: &StickyPaintFrame<'_>,
        line_height: Pixels,
        window: &mut Window,
        cx: &mut App,
    ) {
        window.set_cursor_style(CursorStyle::PointingHand, &self.hitbox);
        // The pins block the text's own press handling, so they take presses here.
        window.on_mouse_event({
            let state = state.clone();
            let hitbox = self.hitbox.clone();
            move |event: &MouseDownEvent, phase, window, cx| {
                if !phase.bubble()
                    || event.button != MouseButton::Left
                    || !hitbox.is_hovered(window)
                {
                    return;
                }
                let clicked = state.update(cx, |state, cx| {
                    state.click_sticky_line(event.position, window, cx)
                });
                if clicked {
                    window.prevent_default();
                    cx.stop_propagation();
                }
            }
        });
        let viewport = frame.viewport;
        window.with_content_mask(Some(ContentMask { bounds: viewport }), |window| {
            for row in self.rows.iter().rev() {
                let y = viewport.origin.y + row.top;
                window.paint_quad(fill(
                    Bounds::new(
                        point(viewport.origin.x, y),
                        size(viewport.size.width, line_height),
                    ),
                    frame.background,
                ));
                window.with_content_mask(frame.text_mask.clone(), |window| {
                    _ = row.text.paint(
                        point(frame.text_x, y),
                        line_height,
                        TextAlign::Left,
                        None,
                        window,
                        cx,
                    );
                });
                if frame.gutter.size.width > px(0.) {
                    window.paint_quad(fill(
                        Bounds::new(
                            point(frame.gutter.origin.x, y),
                            size(frame.gutter.size.width, line_height),
                        ),
                        frame.gutter_background,
                    ));
                }
                if let Some(number) = row.number.as_ref() {
                    let x = viewport.origin.x + (frame.line_number_x)(number.width);
                    _ = number.paint(
                        point(x, y + frame.line_number_baseline_offset),
                        line_height,
                        TextAlign::Left,
                        None,
                        window,
                        cx,
                    );
                }
            }
            let bottom = self
                .rows
                .iter()
                .map(|row| row.top + line_height)
                .fold(px(0.), Pixels::max);
            window.paint_quad(fill(
                Bounds::new(
                    point(viewport.origin.x, viewport.origin.y + bottom),
                    size(viewport.size.width, px(1.)),
                ),
                frame.separator,
            ));
        });
    }
}
