//! Opens the folds that hide the current Find in File match.
//!
//! While the query is being typed, every keystroke has a hit of its own. The folds opened for it
//! close again with the next keystroke, and the search starts over from the same place, so that
//! only the folds around the last hit stay open.

use creso_kit::Context;
use creso_kit::component::input::{BufferPoint, EditorState, Rope, RopeExt as _};
use num_traits::ToPrimitive as _;

use crate::fold_targets::folds_hiding;

/// What showing the hit of a half-typed query changed in the editor.
#[derive(Debug)]
pub(super) struct TypedReveal {
    /// First lines of the opened folds.
    folds: Vec<usize>,
    /// Where the search started, and the scroll position there.
    origin: SearchOrigin,
    /// The text and caret at that time. Once either changed, the folds stay as they are.
    text: Rope,
    cursor: usize,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct SearchOrigin {
    offset: usize,
    scroll_y: f64,
}

impl TypedReveal {
    /// Closes the opened folds and scrolls back, before the next query is searched. `None` when
    /// the user has worked in the text since.
    pub(super) fn undo(
        self,
        ed: &mut EditorState,
        cx: &mut Context<'_, EditorState>,
    ) -> Option<SearchOrigin> {
        if ed.cursor() != self.cursor || *ed.text() != self.text {
            return None;
        }
        for start in self.folds {
            ed.set_folded(start, true, cx);
        }
        ed.set_scroll_y_f64(self.origin.scroll_y, cx);
        Some(self.origin)
    }
}

/// Shows the hit of a changed query if a fold hides it. `origin` is where the search started
/// before the last keystroke, when that one had opened folds.
pub(super) fn show_typed_match(
    ed: &mut EditorState,
    origin: Option<SearchOrigin>,
    cx: &mut Context<'_, EditorState>,
) -> Option<TypedReveal> {
    if let Some(origin) = origin {
        ed.select_search_match_at(origin.offset, cx);
    }
    let origin = origin.or_else(|| {
        Some(SearchOrigin {
            offset: ed.search_session().anchor_offset?,
            scroll_y: ed.scroll_y_f64(),
        })
    });
    let folds = reveal_folded_match(ed, cx);
    if folds.is_empty() {
        return None;
    }
    Some(TypedReveal {
        folds,
        origin: origin?,
        text: ed.text().clone(),
        cursor: ed.cursor(),
    })
}

/// Opens the folds that hide the current match, scrolls to it, and returns the first lines of
/// these folds. A match that no fold hides changes nothing.
pub(super) fn reveal_folded_match(
    ed: &mut EditorState,
    cx: &mut Context<'_, EditorState>,
) -> Vec<usize> {
    // The cheap way out for every keystroke in the find field.
    if ed.display_map().folded_ranges().is_empty() {
        return Vec::new();
    }
    let matcher = &ed.search_session().matcher;
    let Some(range) = matcher
        .matched_ranges()
        .get(matcher.current_match_index())
        .cloned()
    else {
        return Vec::new();
    };
    let first = ed.text().offset_to_point(range.start).row;
    // The line of the last character: a match may end with a line break.
    let last_offset = range.end.saturating_sub(1).max(range.start);
    let last = ed.text().offset_to_point(last_offset).row;
    let folds = folds_hiding(ed.display_map().folded_ranges(), first, last);
    for &start in &folds {
        ed.set_folded(start, false, cx);
    }
    if !folds.is_empty() {
        center_offset(ed, range.start, cx);
    }
    folds
}

/// Scrolls the line of `offset` to the middle of the editor. `false` before the first layout.
pub(super) fn center_offset(
    ed: &mut EditorState,
    offset: usize,
    cx: &mut Context<'_, EditorState>,
) -> bool {
    let Some(line_height) = ed.line_height() else {
        return false;
    };
    let viewport_h = f64::from(f32::from(ed.input_bounds().size.height));
    let line_h = f64::from(f32::from(line_height));
    if line_h <= 0.0 || viewport_h <= 0.0 {
        return false;
    }
    let point = ed.text().offset_to_point(offset);
    let display_row = ed
        .display_map()
        .buffer_pos_to_display_pos(BufferPoint::new(point.row, point.column))
        .row;
    let row_top = display_row.to_f64().unwrap_or_default() * line_h;
    ed.set_scroll_y_f64(((viewport_h - line_h) / 2.0 - row_top).min(0.0), cx);
    true
}
