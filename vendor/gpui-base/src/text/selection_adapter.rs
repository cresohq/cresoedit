use std::{
    cell::RefCell,
    
    rc::Rc,
};

use crate::{
    GlobalState, TextSelectionCoverage, TextSelectionEndpoint,
    TextSelectionEvent, TextSelectionHandle, TextSelectionRegistration, TextSelectionRun,
    TextSelectionSnapshot,
};
use gpui::{App, Bounds, Hitbox, Pixels, Point, WeakEntity, Window};

use super::{
    TextViewState, inline::InlineSelectionProjection,
};

/// The selection the view was last told about.
#[derive(Default)]
struct SeenSelection {
    ends: Option<(TextSelectionEndpoint, TextSelectionEndpoint)>,
    coverage: TextSelectionCoverage,
    is_selecting: bool,
}

impl SeenSelection {
    fn new(snapshot: Option<TextSelectionSnapshot>) -> Self {
        snapshot.map_or_else(Self::default, |snapshot| Self {
            ends: Some((snapshot.anchor(), snapshot.cursor())),
            coverage: snapshot.coverage(),
            is_selecting: snapshot.is_selecting(),
        })
    }

    /// Records `snapshot` and returns whether it differs. Origin and scroll
    /// changes only alter the window projection. They must not turn a held
    /// logical range back into a hit test in reflowed text.
    fn update(&mut self, snapshot: Option<TextSelectionSnapshot>) -> bool {
        let next = Self::new(snapshot);
        let changed = self.ends != next.ends
            || (snapshot.is_some()
                && (self.coverage != next.coverage || self.is_selecting != next.is_selecting));
        *self = next;
        changed
    }
}

/// TextView's renderer-specific bridge to base-owned window selection.
#[derive(Clone)]
pub(super) struct TextViewSelectionAdapter {
    selection: TextSelectionHandle,
    // Selection endpoints shared with the clipboard callback and selection reports.
    seen: Rc<RefCell<SeenSelection>>,
    /// What the view's text painted this frame, shared by the adapter's
    /// clones. Inlines report it as they paint, through a read of the view's
    /// state: reporting it is not a change of the view.
    frame: Rc<RefCell<PaintedText>>,
    layout_revision: Option<usize>,
}

/// The text a [`TextViewSelectionAdapter`]'s view painted this frame.
#[derive(Default)]
pub(super) struct PaintedText {
    text_bounds: Vec<Bounds<Pixels>>,
    text_runs: Vec<TextSelectionRun>,
    /// Each with the table cell it painted in, if any.
    pub(super) copy_projections: Vec<(InlineSelectionProjection, Option<Bounds<Pixels>>)>,
    /// The caret boxes at the first and last selected character painted this
    /// frame, where the touch handles go.
    selection_edges: Option<(Bounds<Pixels>, Bounds<Pixels>)>,
}

impl TextViewSelectionAdapter {
    pub(super) fn new(view: WeakEntity<TextViewState>, cx: &mut App) -> Self {
        let selection = TextSelectionHandle::new("", cx);
        let seen = Rc::new(RefCell::new(SeenSelection::default()));
        let frame = Rc::new(RefCell::new(PaintedText::default()));

        let view_for_events = view.clone();
        let seen_for_events = seen.clone();
        selection
            .subscribe(
                move |event, cx| match event {
                    TextSelectionEvent::SelectionChanged(snapshot) => {
                        let snapshot = *snapshot;
                        let _ = view_for_events.update(cx, |state, cx| {
                            let changed = seen_for_events.borrow_mut().update(snapshot);
                            if snapshot.is_none() || changed {
                                state.preserve_inline_selection = false;
                            }
                            state.is_selecting =
                                snapshot.is_some_and(|snapshot| snapshot.is_selecting());
                            if state.is_selecting {
                                state.end_multi_click_selection(cx);
                            }
                            cx.notify();
                        });
                    }
                    TextSelectionEvent::Cleared => {}
                    TextSelectionEvent::TouchSelectionChanged => {
                        let _ = view_for_events.update(cx, |_, cx| cx.notify());
                    }
                },
                cx,
            )
            .detach();

        let view_for_clear = view.clone();
        let seen_for_clear = seen.clone();
        selection.clear_with(
            move |cx| {
                seen_for_clear.replace(SeenSelection::default());
                let _ = view_for_clear.update(cx, |state, cx| {
                    state.reset_selection();
                    cx.notify();
                });
            },
            cx,
        );

        let view_for_copy = view.clone();
        selection.copy_with(
            move |cx| {
                let Some(view) = view_for_copy.upgrade() else {
                    return String::new();
                };
                let state = view.read(cx);
                // Use the same projection refresh for selection reports and copy.
                state.selection_adapter.selected_text(state, cx)
            },
            cx,
        );

        selection.focus_with(
            move |window, cx| {
                let Some(view) = view.upgrade() else {
                    return;
                };
                let focus_handle = view.read(cx).focus_handle.clone();
                view.update(cx, |state, _| state.is_selecting = true);
                focus_handle.focus(window, cx);
            },
            cx,
        );

        Self {
            selection,
            seen,
            frame,
            layout_revision: None,
        }
    }

    pub(super) fn update_layout_revision(&mut self, revision: usize, is_selecting: bool) -> bool {
        let changed = self
            .layout_revision
            .is_some_and(|previous| previous != revision);
        if !changed || !is_selecting {
            self.layout_revision = Some(revision);
        }
        changed && !is_selecting
    }

    pub(super) fn clear_copy_projections(&self, cx: &App) {
        self.selection.clear_table_cell_selection(cx);
        self.frame.borrow_mut().copy_projections.clear();
    }

    /// Registers `projection` as it paints, with the table cell it is in.
    pub(super) fn register_copy_projection(&self, projection: InlineSelectionProjection, cx: &App) {
        let cell = GlobalState::global(cx).table_cell();
        self.frame
            .borrow_mut()
            .copy_projections
            .push((projection, cell));
    }

    /// Starts recording what the view paints.
    pub(super) fn begin_frame(&self) {
        let mut frame = self.frame.borrow_mut();
        frame.text_bounds.clear();
        frame.text_runs.clear();
        frame.copy_projections.clear();
        frame.selection_edges = None;
    }

    /// Records one inline's painted selection ends. Inlines paint in document
    /// order, so the first start and the last end are the view's.
    pub(super) fn register_selection_edges(&self, start: Bounds<Pixels>, end: Bounds<Pixels>) {
        let mut frame = self.frame.borrow_mut();
        let first = frame.selection_edges.map_or(start, |(first, _)| first);
        frame.selection_edges = Some((first, end));
    }

    pub(super) fn register_text_run(&self, run: TextSelectionRun) {
        self.frame.borrow_mut().text_runs.push(run);
    }

    pub(super) fn register_inline(&self, bounds: Vec<Bounds<Pixels>>) {
        self.frame.borrow_mut().text_bounds.extend(bounds);
    }

    pub(super) fn register(
        &self,
        hitbox: Hitbox,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let frame = self.frame.borrow();
        self.selection.set_hit_test_runs(&frame.text_runs, cx);
        let registration = TextSelectionRegistration::new(hitbox, bounds)
            .in_paint_order()
            .with_text_bounds(frame.text_bounds.clone())
            .with_rendered_element(&self.selection, window, cx);
        let registration = match frame.selection_edges {
            Some((start, end)) => registration.with_selection_edges(start, end),
            None => registration,
        };
        drop(frame);
        self.selection.register(registration, window, cx);
    }

    /// Lays out the touch handles this view owns; see
    /// [`TextSelectionHandle::prepaint_touch_handles`].
    pub(super) fn prepaint_touch_handles(
        &self,
        window: &mut Window,
        cx: &App,
    ) -> crate::TouchHandleLayout {
        self.selection.prepaint_touch_handles(window, cx)
    }

    /// Paints the touch handles this view owns, after its content for the
    /// frame; see [`TextSelectionHandle::paint_touch_handles`].
    pub(super) fn paint_touch_handles(
        &self,
        layout: &crate::TouchHandleLayout,
        color: gpui::Hsla,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.selection
            .paint_touch_handles(layout, color, window, cx);
    }

    pub(super) fn record_table_cell(&self, bounds: Bounds<Pixels>, cx: &App) {
        self.selection.record_table_cell(bounds, cx);
    }

    pub(super) fn painted_selection_points(
        &self,
        cx: &App,
    ) -> Option<(Point<Pixels>, Point<Pixels>)> {
        let (anchor, cursor) = self.selection_points(cx)?;
        crate::global_state::confine_to_cell(
            self.selection
                .table_cell_selection(cx)
                .map(|bounds| (anchor, bounds)),
            GlobalState::global(cx).table_cell(),
            anchor,
            cursor,
        )
    }

    pub(super) fn selection_points(&self, cx: &App) -> Option<(Point<Pixels>, Point<Pixels>)> {
        let points = self.selection.snapshot(cx)?.window_points()?;
        Some((points.anchor(), points.cursor()))
    }

    // The text this view contributes to a copy or selection report.
    pub(super) fn selected_text(&self, state: &TextViewState, cx: &App) -> String {
        if !state.has_current_copy_document() {
            return String::new();
        }
        let selection_id = self.selection.entity_id();
        // Read the handle itself: event subscribers may not have run
        // yet when input and Copy arrive in the same App update.
        let current = SeenSelection::new(self.selection.snapshot(cx));
        let previous = self.seen.borrow();
        let range_changed =
            current.ends != previous.ends || current.coverage != previous.coverage;
        drop(previous);
        let anchor_cell = self.selection.table_cell_selection(cx);
        // Gesture snapshots are current before paint. Refresh the rich
        // document's byte ranges from its retained native layouts
        // before its serializer reads them.
        if !state.has_view_selection() && (!state.preserve_inline_selection || range_changed) {
            if let Some((start, end)) = state.selection_points(cx) {
                // Only represented source states are refreshed.
                // Offscreen AST selections retain their logical ends.
                let frame = self.frame.borrow();
                for (projection, _) in &frame.copy_projections {
                    projection.reset();
                }
                for (projection, cell) in &frame.copy_projections {
                    match crate::global_state::confine_to_cell(
                        anchor_cell.map(|bounds| (start, bounds)),
                        *cell,
                        start,
                        end,
                    ) {
                        Some((start, end)) => projection.project(start, end),
                        None => projection.reset(),
                    }
                }
            }
        }
        let whole = if anchor_cell.is_some() {
            // A drag in a table cell belongs to the view it started in.
            let starts_here = current
                .ends
                .is_some_and(|(anchor, _)| anchor.entity_id() == Some(selection_id));
            if !starts_here {
                return String::new();
            }
            false
        } else {
            current.ends.is_some() && current.coverage == TextSelectionCoverage::Full
        };
        state.selected_text_in(whole)
    }

    pub(super) fn set_local_selection(&self, active: bool, cx: &mut App) {
        self.selection.set_local_selection(active, cx);
    }

    /// See [`TextSelectionHandle::hold_multi_click`].
    pub(super) fn hold_multi_click(
        &self,
        start: Bounds<Pixels>,
        end: Bounds<Pixels>,
        click_count: usize,
        cx: &mut App,
    ) {
        self.selection.hold_multi_click(start, end, click_count, cx);
    }

    pub(super) fn is_part_of_window_selection(&self, cx: &App) -> bool {
        let id = self.selection.entity_id();
        self.selection.snapshot(cx).is_some_and(|snapshot| {
            snapshot.anchor().entity_id() == Some(id) || snapshot.cursor().entity_id() == Some(id)
        })
    }

    pub(super) fn has_selection_snapshot(&self, cx: &App) -> bool {
        self.selection.snapshot(cx).is_some()
    }

    /// CresoEdit patch: whether text is being selected or is selected; a click leaves an empty
    /// range, which selects nothing.
    pub(super) fn has_selected_range(&self, cx: &App) -> bool {
        self.selection.snapshot(cx).is_some_and(|snapshot| {
            snapshot.is_selecting()
                || snapshot.coverage() != crate::TextSelectionCoverage::Bounded
                || snapshot.anchor() != snapshot.cursor()
        })
    }

    #[cfg(test)]
    pub(super) fn text_bounds(&self) -> Vec<Bounds<Pixels>> {
        self.frame.borrow().text_bounds.clone()
    }

    /// Just inside the character at `index` of the text run painted this
    /// frame with `text`, in the middle of its row.
    #[cfg(test)]
    pub(super) fn text_position(&self, text: &str, index: usize) -> Point<Pixels> {
        let frame = self.frame.borrow();
        let layout = frame
            .text_runs
            .iter()
            .find(|run| run.text().as_ref() == text)
            .unwrap()
            .layout();
        layout.position_for_index(index).unwrap()
            + gpui::point(gpui::px(1.), layout.line_height() / 2.)
    }

    #[cfg(test)]
    pub(super) fn first_text_position(&self, index: usize) -> Point<Pixels> {
        let frame = self.frame.borrow();
        let layout = frame.text_runs.first().unwrap().layout();
        layout.position_for_index(index).unwrap()
            + gpui::point(Pixels::ZERO, layout.line_height() / 2.)
    }
}
