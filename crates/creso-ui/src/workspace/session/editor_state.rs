//! Saves and restores the split layout and each file's caret, selection, and scroll position.
//!
//! Positions are read only at the session save points (tab open and close, project switch,
//! window activation, close, and quit), never per keystroke, caret move, or scroll.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use creso_core::editor_session::{clamp_point, offset_from_scroll_top, scroll_top_from_offset};
use creso_core::{DocumentId, EditorSession, FileView, SplitTree};
use creso_kit::component::input::{Position, RopeExt as _};
use creso_kit::{App, Context, Window};

use crate::workspace::CresoWorkspace;

/// Tabs to bring back when a window or project opens.
#[derive(Debug, Clone, Default)]
pub(crate) struct RestoredTabs {
    /// Files to open, in tab order.
    pub(crate) files: Vec<PathBuf>,
    /// File to bring to the front when no saved layout says otherwise.
    pub(crate) active: Option<PathBuf>,
    /// Saved panes and file positions.
    pub(crate) editor: EditorSession,
}

impl RestoredTabs {
    /// Tabs without a saved layout or positions.
    pub(crate) fn plain(files: Vec<PathBuf>, active: Option<PathBuf>) -> Self {
        Self {
            files,
            active,
            editor: EditorSession::default(),
        }
    }

    /// Whether there is nothing to restore.
    pub(crate) const fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }
}

fn doc_path(ws: &CresoWorkspace, doc_id: DocumentId) -> Option<PathBuf> {
    ws.tabs.document(doc_id)?.path().map(Path::to_path_buf)
}

/// Panes and tabs, without reading any editor. Empty without a split: a single pane is what
/// `open_files` and `active_file` already say, and leaving it out keeps such sessions as they
/// were before layouts were saved.
pub(crate) fn capture_layout(ws: &CresoWorkspace) -> EditorSession {
    let panes = capture_panes(ws);
    if panes.layout.len() <= 1 {
        return EditorSession::default();
    }
    panes
}

fn capture_panes(ws: &CresoWorkspace) -> EditorSession {
    let (layout, focused_pane) = ws.layout.to_saved(|id| doc_path(ws, id));
    EditorSession {
        layout,
        focused_pane,
        files: Vec::new(),
    }
}

/// Like [`capture`], for the session of a project. That has no active file of its own, so a single
/// pane with tabs is saved as well: it says which one was in front.
pub(crate) fn capture_for_project(ws: &CresoWorkspace, cx: &App) -> EditorSession {
    let session = capture(ws, cx);
    if ws.tabs.documents().is_empty() {
        return session;
    }
    EditorSession {
        files: session.files,
        ..capture_panes(ws)
    }
}

/// Panes, tabs, and the position of every open file that has moved from its start.
pub(crate) fn capture(ws: &CresoWorkspace, cx: &App) -> EditorSession {
    let mut session = capture_layout(ws);
    let mut seen = HashSet::new();
    for pane_id in ws.layout.all_pane_ids() {
        let Some(pane) = ws.layout.pane(pane_id) else {
            continue;
        };
        for &doc_id in &pane.tabs {
            if seen.insert(doc_id)
                && let Some(view) = file_view(ws, doc_id, cx)
                && !view.is_origin()
            {
                session.files.push(view);
            }
        }
    }
    session
}

/// Caret, selection, and scroll position of an open file's editor.
pub(crate) fn file_view(ws: &CresoWorkspace, doc_id: DocumentId, cx: &App) -> Option<FileView> {
    let path = doc_path(ws, doc_id)?;
    let slot = ws.editors.get(&doc_id)?;
    let editor = slot.state.read(cx);
    let range = editor.selected_range();
    let (anchor, head) = if editor.is_selection_reversed() {
        (range.end, range.start)
    } else {
        (range.start, range.end)
    };
    let text = editor.text();
    let head = text.offset_to_position(head);
    let anchor = text.offset_to_position(anchor);
    // An editor that was never shown has not applied its restored offset yet.
    let scroll_top = match slot.restored_scroll_top {
        Some(top) if editor.line_height().is_none() => top,
        _ => scroll_top_from_offset(editor.scroll_y_f64()),
    };
    let selected = anchor != head;
    Some(FileView {
        path,
        line: head.line,
        column: head.character,
        anchor_line: selected.then_some(anchor.line),
        anchor_column: selected.then_some(anchor.character),
        scroll_top,
    })
}

/// Moves an open file's editor to a saved position, or as near as the file allows now.
fn apply_file_view(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    view: &FileView,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let Some(slot) = ws.editors.get_mut(&doc_id) else {
        return;
    };
    slot.restored_scroll_top = Some(view.scroll_top);
    slot.state.update(cx, |editor, cx| {
        let text = editor.text();
        let line_count = text.lines_len();
        let offset_of = |point: (u32, u32)| {
            let (line, column) = clamp_point(point, line_count);
            text.position_to_offset(&Position::new(line, column))
        };
        let head = offset_of(view.caret());
        let anchor = offset_of(view.anchor());
        let (range, reversed) = if head < anchor {
            (head..anchor, true)
        } else {
            (anchor..head, false)
        };
        editor.set_selected_range_with_direction(range, reversed, cx);
        editor.set_scroll_y_f64(offset_from_scroll_top(view.scroll_top), cx);
    });
}

/// Applies the saved positions in `editor` to the open files they name.
pub(crate) fn apply_file_views(
    ws: &mut CresoWorkspace,
    editor: &EditorSession,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    for view in &editor.files {
        if let Some(doc_id) = ws.tabs.document_id_for_path(&view.path) {
            apply_file_view(ws, doc_id, view, cx);
        }
    }
}

/// Rebuilds the saved split layout from the files that opened. Open tabs the layout does not
/// place stay in the focused pane. Returns `false` when there was no layout to restore.
pub(crate) fn restore_split_layout(
    ws: &mut CresoWorkspace,
    editor: &EditorSession,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) -> bool {
    let tabs = &ws.tabs;
    let Some(mut tree) = SplitTree::from_saved(&editor.layout, editor.focused_pane, |path| {
        tabs.document_id_for_path(path)
    }) else {
        return false;
    };
    let focused = tree.focused_pane();
    let active = tree.active_document();
    for pane_id in ws.layout.all_pane_ids() {
        let Some(pane) = ws.layout.pane(pane_id) else {
            continue;
        };
        for doc_id in pane.visible_tabs() {
            if !tree.is_doc_open_anywhere(doc_id) {
                tree.open_in_pane(focused, doc_id);
            }
        }
    }
    if let (Some(doc_id), Some(pane)) = (active, tree.pane_mut(focused)) {
        pane.select_doc(doc_id);
    }
    ws.layout = tree;
    if let Some(doc_id) = active {
        ws.select_tab_in_pane(focused, doc_id, window, cx);
    }
    true
}
