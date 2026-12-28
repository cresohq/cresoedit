//! Placeholder session of one editor: Tab / Shift-Tab between stops, Esc and
//! Undo end it, edits and caret moves keep it up to date.

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use creso_core::DocumentId;
use creso_core::snippets::{SnippetEdit, SnippetSession, StopMove, shrink_edit};
use creso_kit::component::input::{EditorState, InputEdit, Rope};
use creso_kit::{Context, Entity, Focusable as _, Window};

use crate::workspace::CresoWorkspace;

/// Placeholder session of one editor plus the text after the last edit it saw.
#[derive(Default)]
pub(crate) struct SnippetSlot {
    session: Option<SnippetSession>,
    /// O(1) rope snapshot after the last applied edit; only kept while a
    /// session runs, to narrow whole-document edits (IME commits).
    last_text: Option<Rope>,
}

impl SnippetSlot {
    /// Replaces the running session (if any) with `session`.
    pub(crate) fn start(&mut self, session: Option<SnippetSession>) {
        self.session = session;
        self.last_text = None;
    }

    /// Ends the running session.
    pub(crate) fn end(&mut self) {
        self.start(None);
    }

    const fn is_active(&self) -> bool {
        self.session.is_some()
    }
}

/// Session slot shared by the editor's completion hook and the workspace.
pub(crate) type SnippetSessionHandle = Rc<RefCell<SnippetSlot>>;

/// Feeds editor edits into the session; ends it when an edit breaks it.
/// No session: one `RefCell` borrow and nothing else.
pub(crate) fn apply_session_edits<'a>(
    handle: &SnippetSessionHandle,
    edits: impl IntoIterator<Item = &'a (InputEdit, Rope)>,
) {
    let mut slot = handle.borrow_mut();
    let SnippetSlot { session, last_text } = &mut *slot;
    let Some(active) = session.as_mut() else {
        return;
    };
    for (edit, after) in edits {
        let mut edit = SnippetEdit {
            start: edit.start_byte,
            old_end: edit.old_end_byte,
            new_end: edit.new_end_byte,
        };
        // Committed compositions arrive as one edit over the whole document.
        if let Some(before) = last_text.as_ref()
            && edit.start == 0
            && edit.old_end == before.len()
            && edit.new_end == after.len()
        {
            edit = shrink_edit(&before.to_string(), &after.to_string());
        }
        if !active.apply_edit(edit) {
            *session = None;
            *last_text = None;
            return;
        }
        *last_text = Some(after.clone());
    }
}

/// Ends the session once the selection leaves the inserted snippet.
pub(crate) fn end_session_outside(handle: &SnippetSessionHandle, selection: &Range<usize>) {
    let mut slot = handle.borrow_mut();
    if slot
        .session
        .as_ref()
        .is_some_and(|session| !session.contains(selection))
    {
        slot.end();
    }
}

fn select_ranges(
    state: &Entity<EditorState>,
    ranges: Vec<Range<usize>>,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    state.update(cx, |editor, cx| {
        let mut ranges = ranges.into_iter();
        if let Some(first) = ranges.next() {
            editor.set_selected_range(first, cx);
        }
        for range in ranges {
            editor.add_selection(range, cx);
        }
    });
}

/// The session of a focused editor, if one is running.
fn focused_snippet_session(
    workspace: &CresoWorkspace,
    doc_id: DocumentId,
    window: &Window,
    cx: &Context<'_, CresoWorkspace>,
) -> Option<(Entity<EditorState>, SnippetSessionHandle)> {
    let slot = workspace.editors.get(&doc_id)?;
    if !slot.snippet_session.borrow().is_active()
        || !slot.state.read(cx).focus_handle(cx).is_focused(window)
    {
        return None;
    }
    Some((slot.state.clone(), slot.snippet_session.clone()))
}

/// Tab / Shift-Tab inside a session: moves between stops instead of indenting.
pub(crate) fn move_snippet_stop(
    workspace: &CresoWorkspace,
    doc_id: DocumentId,
    forward: bool,
    window: &Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let Some((state, handle)) = focused_snippet_session(workspace, doc_id, window, cx) else {
        return;
    };
    let step = {
        let mut slot = handle.borrow_mut();
        let Some(session) = slot.session.as_mut() else {
            return;
        };
        let step = if forward {
            session.next_stop()
        } else {
            session.previous_stop()
        };
        if matches!(step, StopMove::Finish(_)) {
            slot.end();
        }
        step
    };
    workspace.dismiss_editor_completions(doc_id, cx);
    let (StopMove::Select(ranges) | StopMove::Finish(ranges)) = step;
    select_ranges(&state, ranges, cx);
    cx.stop_propagation();
}

/// Esc ends the session unless it closes the completion menu first.
pub(crate) fn escape_snippet_session(
    workspace: &CresoWorkspace,
    doc_id: DocumentId,
    window: &Window,
    cx: &Context<'_, CresoWorkspace>,
) {
    let Some((state, handle)) = focused_snippet_session(workspace, doc_id, window, cx) else {
        return;
    };
    if !state.read(cx).completion_menu_state().open {
        handle.borrow_mut().end();
    }
}

/// Undo / Redo replace text the session cannot track: end it.
pub(crate) fn end_snippet_session(workspace: &CresoWorkspace, doc_id: DocumentId) {
    if let Some(slot) = workspace.editors.get(&doc_id) {
        slot.snippet_session.borrow_mut().end();
    }
}
