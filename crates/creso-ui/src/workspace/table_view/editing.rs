//! Editing one cell in place, moving the active cell, and applying grid edits to the text.

use std::ops::Range;

use creso_core::table::{CellChanges, TextEdit, set_cells};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::input::{
    Escape, Indent, IndentInline, InputEvent, Outdent, OutdentInline, Textarea, TextareaState,
};
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement as _,
    KeyDownEvent, MouseButton, ParentElement as _, Styled as _, Subscription, Window, div, px,
};

use super::layout::{self, FONT_SIZE, ROW_HEIGHT};
use super::rows::GridModel;
use super::selection::Motion;
use super::{Phase, TableView};

/// The cell being edited and its input.
pub(super) struct CellEditor {
    /// Index among the shown rows (where the input is drawn).
    index: usize,
    record: usize,
    column: usize,
    original: String,
    input: Entity<TextareaState>,
    _subscription: Subscription,
}

/// The text a key press types, if it types any (no shortcuts or control keys).
pub(super) fn typed_text(event: &KeyDownEvent) -> Option<&str> {
    let modifiers = event.keystroke.modifiers;
    if modifiers.control || modifiers.platform || modifiers.function {
        return None;
    }
    event
        .keystroke
        .key_char
        .as_deref()
        .filter(|text| !text.is_empty() && !text.chars().any(char::is_control))
}

impl TableView {
    /// Whether the input of the cell being edited has the focus.
    pub(super) fn cell_editor_focused(&self, window: &Window, cx: &gpui_kit::App) -> bool {
        self.editing.as_ref().is_some_and(|edit| {
            gpui_kit::Focusable::focus_handle(edit.input.read(cx), cx).is_focused(window)
        })
    }

    /// The record shown at `index`, or the new record it would add past the last one
    /// (`None` past the end of a filtered view).
    pub(super) fn record_at(&self, index: usize) -> Option<usize> {
        self.rows.record(index).or_else(|| {
            (!self.rows.is_filtered())
                .then(|| self.first_row() + index)
                .filter(|_| index >= self.rows.len())
        })
    }

    /// Starts editing the active cell, with `initial` replacing its value (a typed key) or
    /// the value itself.
    pub(super) fn start_edit(
        &mut self,
        initial: Option<String>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.editing.is_some() || !self.can_edit(cx) {
            return;
        }
        let (index, column) = self.selection.active;
        let Some(record) = self.record_at(index) else {
            return;
        };
        self.selection.anchor = None;
        let original = self.table.value(&self.table_rope, record, column);
        let value = initial.unwrap_or_else(|| original.clone());
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 8)
                .submit_on_enter(true)
                .default_value(value)
        });
        let subscription = cx.subscribe_in(
            &input,
            window,
            |this, input, event: &InputEvent, window, cx| {
                let current = this
                    .editing
                    .as_ref()
                    .is_some_and(|edit| &edit.input == input);
                match event {
                    InputEvent::PressEnter { shift: false, .. } if current => {
                        this.commit_edit(Some(Motion::Down), true, window, cx);
                    }
                    InputEvent::Blur if current => this.commit_edit(None, false, window, cx),
                    _ => {}
                }
            },
        );
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            let end = input.text().len();
            input.set_selected_range(end..end, cx);
        });
        self.editing = Some(CellEditor {
            index,
            record,
            column,
            original,
            input,
            _subscription: subscription,
        });
        self.reveal_active();
        cx.notify();
    }

    /// Writes the edited value (when it changed), then moves by `motion`. `refocus` gives
    /// the focus back to the grid (not when the input lost it to another view).
    pub(super) fn commit_edit(
        &mut self,
        motion: Option<Motion>,
        refocus: bool,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(edit) = self.editing.take() else {
            return;
        };
        let value = edit.input.read(cx).value().to_string();
        let applied = value != edit.original && {
            let mut changes = CellChanges::new();
            changes
                .entry(edit.record)
                .or_default()
                .insert(edit.column, value);
            self.set_values(&changes, window, cx)
        };
        if refocus {
            self.focus.focus(window, cx);
        }
        if applied {
            // The table follows the edit when the editor reports it; a new last row only
            // exists to move into after that.
            self.pending_motion = motion;
        } else if let Some(motion) = motion {
            self.move_selection(motion, false, cx);
        }
        cx.notify();
    }

    fn cancel_edit(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.editing.take().is_some() {
            self.focus.focus(window, cx);
            cx.notify();
        }
    }

    /// Typing a character on the grid starts editing the active cell with it.
    pub(super) fn on_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.editing.is_some() {
            return;
        }
        let Some(text) = typed_text(event) else {
            return;
        };
        cx.stop_propagation();
        self.start_edit(Some(text.to_owned()), window, cx);
    }

    pub(super) fn move_selection(
        &mut self,
        motion: Motion,
        extend: bool,
        cx: &mut Context<'_, Self>,
    ) {
        if self.editing.is_some() {
            return;
        }
        let page = self.visible_rows().saturating_sub(1);
        self.selection.apply(
            motion,
            extend,
            self.rows.len().max(1),
            self.column_count(),
            page,
        );
        self.reveal_active();
        cx.notify();
    }

    pub(super) fn select_all(&mut self, cx: &mut Context<'_, Self>) {
        if self.editing.is_none() {
            self.selection
                .select_all(self.rows.len().max(1), self.column_count());
            cx.notify();
        }
    }

    /// Sets cell values (by record) as one undo step and widens their columns if needed.
    pub(super) fn set_values(
        &mut self,
        changes: &CellChanges,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        let edits = set_cells(&self.table, &self.table_rope, changes);
        let applied = self.apply(edits, window, cx);
        if applied {
            for (&column, value) in changes.values().flatten() {
                let chars = layout::cell_text(value)
                    .chars()
                    .count()
                    .min(layout::MAX_SIZED_CHARS);
                if self.widths.len() <= column {
                    self.widths.resize(column + 1, layout::MAX_SIZED_CHARS / 6);
                }
                if let Some(width) = self.widths.get_mut(column) {
                    *width = (*width).max(chars);
                }
            }
        }
        applied
    }

    /// Whether the table describes the current text, so a grid edit can be applied.
    pub(super) fn can_edit(&mut self, cx: &mut Context<'_, Self>) -> bool {
        if self.phase != Phase::Ready || self.stale {
            self.set_notice("The table is still being read. Try again in a moment.", cx);
            return false;
        }
        if self.find.filter_pending() {
            // The shown rows would map to records of the text before the last edit.
            self.set_notice("The filter is being updated. Try again in a moment.", cx);
            return false;
        }
        let editor = self.editor.read(cx);
        if !editor.is_editable() {
            self.set_notice("This file is read-only.", cx);
            return false;
        }
        if editor.text().len() != self.table_rope.len() {
            // The text changed without an edit event the grid saw: read it again.
            self.rope = editor.text().clone();
            self.generation = self.generation.wrapping_add(1);
            self.stale = true;
            self.ensure_parsed(cx);
            self.set_notice(
                "The text changed. The table was read again; try once more.",
                cx,
            );
            return false;
        }
        true
    }

    /// Applies grid edits to the editor's text as one undo step. The editor's edit event
    /// then updates the table.
    pub(super) fn apply(
        &mut self,
        edits: Vec<TextEdit>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        if self.editing.is_some() {
            self.set_notice("Finish editing the cell first.", cx);
            return false;
        }
        if edits.is_empty() || !self.can_edit(cx) {
            return false;
        }
        let edits: Vec<(Range<usize>, String)> = edits
            .into_iter()
            .map(|edit| (edit.range, edit.text))
            .collect();
        self.editor
            .update(cx, |editor, cx| editor.apply_edits(&edits, window, cx));
        self.notice = None;
        true
    }

    /// The input over the cell being edited (it grows downward for longer values).
    pub(super) fn render_cell_editor(
        &self,
        model: &GridModel<'_>,
        cx: &Context<'_, Self>,
    ) -> Option<AnyElement> {
        let edit = self.editing.as_ref()?;
        let (x, y) = model.cell_origin(edit.index, edit.column)?;
        let width = model.columns.width(edit.column).max(160.0);
        let theme = cx.theme();
        Some(
            div()
                .id(("table-cell-editor", self.doc_id.raw()))
                .absolute()
                .left(px(x))
                .top(px(y))
                .w(px(width))
                .min_h(px(ROW_HEIGHT))
                .bg(theme.background)
                .border_2()
                .border_color(theme.primary)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_scroll(|_, _, cx| cx.stop_propagation())
                .capture_action(cx.listener(|this, _: &Escape, window, cx| {
                    cx.stop_propagation();
                    this.cancel_edit(window, cx);
                }))
                // The app binds `escape` to `DismissModal`, which wins over the input's own
                // `Escape`.
                .capture_action(cx.listener(|this, _: &crate::actions::DismissModal, window, cx| {
                    cx.stop_propagation();
                    this.cancel_edit(window, cx);
                }))
                .capture_action(cx.listener(|this, _: &IndentInline, window, cx| {
                    cx.stop_propagation();
                    this.commit_edit(Some(Motion::Right), true, window, cx);
                }))
                .capture_action(cx.listener(|this, _: &Indent, window, cx| {
                    cx.stop_propagation();
                    this.commit_edit(Some(Motion::Right), true, window, cx);
                }))
                .capture_action(cx.listener(|this, _: &OutdentInline, window, cx| {
                    cx.stop_propagation();
                    this.commit_edit(Some(Motion::Left), true, window, cx);
                }))
                .capture_action(cx.listener(|this, _: &Outdent, window, cx| {
                    cx.stop_propagation();
                    this.commit_edit(Some(Motion::Left), true, window, cx);
                }))
                .child(
                    Textarea::new(&edit.input)
                        .bordered(false)
                        .text_size(px(FONT_SIZE))
                        .font_family(model.family.clone()),
                )
                .into_any_element(),
        )
    }
}
