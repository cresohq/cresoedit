//! Focusing a file that is already open instead of loading it again.

use creso_core::DocumentId;
use creso_kit::{Context, Window};

use super::PreviewCaret;
use crate::workspace::CresoWorkspace;

/// Shows the open tab of `doc_id` in its pane (or the focused one) and moves its caret.
pub(super) fn focus_existing_document(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    focus_editor: bool,
    caret: Option<PreviewCaret>,
    window: &Window,
    cx: &Context<'_, CresoWorkspace>,
) {
    ws.modal.pending_close = None;
    if let Some(existing_pane) = ws
        .layout
        .all_pane_ids()
        .into_iter()
        .find(|&pid| ws.layout.pane(pid).is_some_and(|p| p.contains(doc_id)))
    {
        ws.layout.set_focused_pane(existing_pane);
        // show_preview on a permanent tab dismisses any inactive browse tab.
        if let Some(old) = ws
            .layout
            .pane_mut(existing_pane)
            .and_then(|pane| pane.show_preview(doc_id))
            && !ws.layout.is_doc_open_anywhere(old)
        {
            ws.tabs.close_by_id(old);
            ws.editors.remove(&old);
            ws.forget_viewers(old);
        }
        ws.sync_sidebar_selection_to_active_document();
    } else {
        ws.layout.open_in_focused(doc_id);
    }
    ws.tabs.select_by_id(doc_id);
    // Opening from Explorer/quick-open must reset tab multi-select so the
    // newly focused tab is the shift-click anchor (not a stale previous tab).
    ws.set_single_tab_selection(ws.layout.focused_pane(), doc_id);
    ws.scroll_active_tab_into_view(ws.layout.focused_pane());
    ws.reveal_active_document_in_sidebar(cx);

    let should_focus = focus_editor || caret.is_some();
    cx.spawn_in(window, async move |this, cx| {
        let _ = this.update_in(cx, |ws, window, cx| {
            if should_focus {
                ws.apply_preview_cursor(doc_id, caret, focus_editor, window, cx);
            }
            ws.update_window_title(window, cx);
            cx.notify();
        });
    })
    .detach();
}
