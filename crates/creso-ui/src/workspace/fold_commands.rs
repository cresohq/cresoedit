//! Fold / Unfold at the cursor and Fold All / Unfold All on the active editor. They work in every
//! language whose highlighter reports fold ranges; the targets are chosen in [`crate::fold_targets`].

use creso_kit::component::input::{EditorState, RopeExt as _};
use creso_kit::{Context, Div, Entity, InteractiveElement as _, Window};

use super::CresoWorkspace;
use crate::actions::{FoldAll, FoldAtCursor, UnfoldAll, UnfoldAtCursor};
use crate::fold_targets::{fold_target, unfold_target, visible_line};

type WorkspaceCx<'a> = Context<'a, CresoWorkspace>;

/// Handles the fold shortcuts on the workspace root.
pub(super) fn with_fold_actions(root: Div, cx: &WorkspaceCx<'_>) -> Div {
    root.on_action(cx.listener(|ws, _: &FoldAtCursor, window, cx| fold_at_cursor(ws, window, cx)))
        .on_action(
            cx.listener(|ws, _: &UnfoldAtCursor, window, cx| unfold_at_cursor(ws, window, cx)),
        )
        .on_action(cx.listener(|ws, _: &FoldAll, window, cx| fold_all(ws, window, cx)))
        .on_action(cx.listener(|ws, _: &UnfoldAll, window, cx| unfold_all(ws, window, cx)))
}

/// Folds the innermost open range around the cursor; again, the range around that.
pub(crate) fn fold_at_cursor(
    ws: &mut CresoWorkspace,
    window: &mut Window,
    cx: &mut WorkspaceCx<'_>,
) {
    let Some(editor) = active_code_editor(ws) else {
        return;
    };
    editor.update(cx, |editor, cx| {
        let line = cursor_line(editor);
        if let Some(start) = fold_target(
            editor.fold_candidates(),
            editor.display_map().folded_ranges(),
            line,
        ) && editor.set_folded(start, true, cx)
        {
            reveal_cursor(editor, line, window, cx);
        }
    });
}

/// Opens the innermost fold at the cursor.
pub(crate) fn unfold_at_cursor(ws: &mut CresoWorkspace, _: &mut Window, cx: &mut WorkspaceCx<'_>) {
    let Some(editor) = active_code_editor(ws) else {
        return;
    };
    editor.update(cx, |editor, cx| {
        if let Some(start) =
            unfold_target(editor.display_map().folded_ranges(), cursor_line(editor))
        {
            editor.set_folded(start, false, cx);
        }
    });
}

pub(crate) fn fold_all(ws: &mut CresoWorkspace, window: &mut Window, cx: &mut WorkspaceCx<'_>) {
    let Some(editor) = active_code_editor(ws) else {
        return;
    };
    editor.update(cx, |editor, cx| {
        let line = cursor_line(editor);
        editor.fold_all(cx);
        reveal_cursor(editor, line, window, cx);
    });
}

pub(crate) fn unfold_all(ws: &mut CresoWorkspace, _: &mut Window, cx: &mut WorkspaceCx<'_>) {
    if let Some(editor) = active_code_editor(ws) {
        editor.update(cx, EditorState::unfold_all);
    }
}

fn active_code_editor(ws: &CresoWorkspace) -> Option<Entity<EditorState>> {
    let doc_id = ws.active_focused_doc_id()?;
    ws.editors.get(&doc_id).map(|slot| slot.state.clone())
}

fn cursor_line(editor: &EditorState) -> usize {
    editor.cursor_position().line as usize
}

/// Moves a cursor that a new fold hides to the end of the fold's first line, as VS Code does.
fn reveal_cursor(
    editor: &mut EditorState,
    line: usize,
    window: &mut Window,
    cx: &mut Context<'_, EditorState>,
) {
    if let Some(start) = visible_line(editor.display_map().folded_ranges(), line) {
        let offset = editor.text().line_end_offset(start);
        let position = editor.text().offset_to_position(offset);
        editor.set_cursor_position(position, window, cx);
    }
}
