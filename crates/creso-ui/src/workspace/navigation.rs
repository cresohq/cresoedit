//! Go Back / Go Forward through cursor jumps. One history per window, across its panes.
//!
//! Jumps record where the caret was before them ([`record_jump_origin`]); the history itself is
//! the pure [`creso_core::nav_history::NavHistory`]. Nothing here runs per keystroke, per caret
//! move, or per frame: only on a jump, an editor click, or a Find step.

use creso_core::DocumentId;
use creso_core::nav_history::{NavLocation, is_far_jump};
use creso_kit::component::input::{EditorState, Position};
use creso_kit::{
    App, Context, Div, InteractiveElement as _, MouseButton, MouseDownEvent, NavigationDirection,
    Window,
};

use super::CresoWorkspace;
use super::documents::PreviewCaret;
use crate::actions::{FocusOtherPane, GoBack, GoForward, OpenCommandSearch};

type WorkspaceCx<'a> = Context<'a, CresoWorkspace>;

/// Which caret moves inside one file count as a jump.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CaretMove {
    /// Only one of at least [`creso_core::nav_history::NAV_FAR_JUMP_LINES`] lines (a click, Find).
    Far,
    /// Any move to another line (a click on a sticky scroll line).
    AnyLine,
}

/// Go Back / Go Forward from the keyboard, menus, and the mouse's back and forward buttons.
pub(super) fn with_navigation_actions(root: Div, cx: &WorkspaceCx<'_>) -> Div {
    let workspace = cx.weak_entity();
    // Captured before any view: no other one uses these buttons. Other clicks pass untouched.
    root.capture_any_mouse_down(move |event: &MouseDownEvent, window, cx| {
        let MouseButton::Navigate(direction) = event.button else {
            return;
        };
        cx.stop_propagation();
        let _ = workspace.update(cx, |ws, cx| match direction {
            NavigationDirection::Back => go_back(ws, window, cx),
            NavigationDirection::Forward => go_forward(ws, window, cx),
        });
    })
    .on_action(cx.listener(|ws, _: &GoBack, window, cx| go_back(ws, window, cx)))
    .on_action(cx.listener(|ws, _: &GoForward, window, cx| go_forward(ws, window, cx)))
    .on_action(cx.listener(|ws, _: &FocusOtherPane, window, cx| focus_other_pane(ws, window, cx)))
    .on_action(cx.listener(|ws, _: &OpenCommandSearch, window, cx| {
        ws.open_quick_open_with_prefix(">", window, cx);
    }))
}

/// Moves the focus to the next split pane.
pub(crate) fn focus_other_pane(
    ws: &mut CresoWorkspace,
    window: &mut Window,
    cx: &mut WorkspaceCx<'_>,
) {
    if let Some(next) = ws.layout.next_pane_id() {
        ws.focus_pane(next, window, cx);
    }
}

/// The caret in the focused pane's file. A file without an editor (image, video) counts as its
/// start; a file that was never saved has no place in the history.
fn current_location(ws: &CresoWorkspace, cx: &App) -> Option<NavLocation> {
    location_of(ws, ws.active_focused_doc_id()?, cx)
}

fn location_of(ws: &CresoWorkspace, doc_id: DocumentId, cx: &App) -> Option<NavLocation> {
    let path = ws.tabs.document(doc_id)?.path()?.to_path_buf();
    let caret = ws
        .editors
        .get(&doc_id)
        .map_or_else(Position::default, |slot| {
            slot.state.read(cx).cursor_position()
        });
    Some(NavLocation::new(path, caret.line, caret.character))
}

/// Records the caret of the focused pane before a jump moves it.
///
/// Reads the focused editor, so it must not run while that editor is being updated.
pub(crate) fn record_jump_origin(ws: &mut CresoWorkspace, cx: &App) {
    if let Some(origin) = current_location(ws, cx) {
        ws.symbols.history.record(origin);
    }
}

/// Records `before` when the caret of `doc_id` has since moved as far as `kind` asks.
fn record_caret_move(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    before: Position,
    kind: CaretMove,
    cx: &App,
) {
    let Some(after) = location_of(ws, doc_id, cx) else {
        return;
    };
    let jumped = match kind {
        CaretMove::Far => is_far_jump(before.line, after.line),
        CaretMove::AnyLine => before.line != after.line,
    };
    if jumped {
        ws.symbols
            .history
            .record(NavLocation::new(after.path, before.line, before.character));
    }
}

/// Runs `step` on the editor of `doc_id` and records the caret before it when the step moved it
/// far away (Find next/previous).
pub(crate) fn step_recording_far_jump(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    window: &mut Window,
    cx: &mut WorkspaceCx<'_>,
    step: impl FnOnce(&mut EditorState, &mut Window, &mut Context<'_, EditorState>),
) {
    let Some(editor) = ws.editors.get(&doc_id).map(|slot| slot.state.clone()) else {
        return;
    };
    let before = editor.read(cx).cursor_position();
    editor.update(cx, |ed, cx| step(ed, window, cx));
    record_caret_move(ws, doc_id, before, CaretMove::Far, cx);
}

/// Called before the editor of `doc_id` handles a mouse press: once a left click has moved the
/// caret, records where it was when the move counts as a jump.
pub(crate) fn note_editor_click(
    ws: &CresoWorkspace,
    doc_id: DocumentId,
    event: &MouseDownEvent,
    window: &Window,
    cx: &mut WorkspaceCx<'_>,
) {
    // Alt+click adds a caret instead of moving the caret.
    if event.button != MouseButton::Left || event.modifiers.alt {
        return;
    }
    let Some(slot) = ws.editors.get(&doc_id) else {
        return;
    };
    let editor = slot.state.read(cx);
    let before = editor.cursor_position();
    let kind = if editor.sticky_line_at(event.position).is_some() {
        CaretMove::AnyLine
    } else {
        CaretMove::Far
    };
    cx.defer_in(window, move |ws, _, cx| {
        record_caret_move(ws, doc_id, before, kind, cx);
    });
}

/// Returns to where the caret was before the latest jump.
pub(crate) fn go_back(ws: &mut CresoWorkspace, window: &mut Window, cx: &mut WorkspaceCx<'_>) {
    let current = current_location(ws, cx);
    if let Some(target) = ws.symbols.history.back(current) {
        show_location(ws, target, window, cx);
    }
}

/// Undoes [`go_back`].
pub(crate) fn go_forward(ws: &mut CresoWorkspace, window: &mut Window, cx: &mut WorkspaceCx<'_>) {
    let current = current_location(ws, cx);
    if let Some(target) = ws.symbols.history.forward(current) {
        show_location(ws, target, window, cx);
    }
}

/// Shows `target` without recording a jump: in the pane that has its tab, or reopened in the
/// focused pane when its tab was closed.
fn show_location(
    ws: &mut CresoWorkspace,
    target: NavLocation,
    window: &Window,
    cx: &WorkspaceCx<'_>,
) {
    let caret = PreviewCaret::from(Position::new(target.line, target.column));
    ws.preview_file(target.path, true, Some(caret), window, cx);
}
