//! **Open** in the Git panel shows a file at its first change instead of at the top.
//!
//! The place comes from the Git gutter marks, which every opened file gets anyway, so opening
//! needs no extra Git call.

use std::ops::Range;
use std::path::PathBuf;

use creso_core::DocumentId;
use creso_git::GutterChangeKind;
use creso_kit::component::RopeExt;
use creso_kit::{Context, Window};

use crate::workspace::CresoWorkspace;
use crate::workspace::documents::PreviewCaret;
use crate::workspace::navigation;

/// Start of the first change, unless the caret is inside a change already.
fn first_change(marks: &[(GutterChangeKind, Range<usize>)], caret: usize) -> Option<usize> {
    let inside = marks
        .iter()
        .any(|(_, range)| range.contains(&caret) || range.start == caret);
    if inside {
        return None;
    }
    marks.first().map(|(_, range)| range.start)
}

/// Opens the file `path` and shows its first change against `HEAD`.
pub(super) fn open_at_first_change(
    ws: &mut CresoWorkspace,
    path: PathBuf,
    window: &Window,
    cx: &Context<'_, CresoWorkspace>,
) {
    let open_id = ws.tabs.document_id_for_path(&path);
    let Some(slot) = open_id.and_then(|id| ws.editors.get(&id)) else {
        ws.preview_file(path.clone(), true, None, window, cx);
        // After `preview_file`, which drops the request of the file opened before.
        ws.git.change_to_show = Some(path);
        return;
    };
    let editor = slot.state.read(cx);
    let caret = first_change(&slot.minimap.git_marks(), editor.cursor())
        .map(|offset| PreviewCaret::from(editor.text().offset_to_position(offset)));
    if caret.is_some() {
        navigation::record_jump_origin(ws, cx);
    }
    ws.preview_file(path, true, caret, window, cx);
}

/// Shows the first change of `doc_id` if the Git panel just opened it. Called once its gutter
/// marks are known; `current` is false when the text changed since they were computed.
pub(super) fn show_requested(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    current: bool,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let Some(path) = &ws.git.change_to_show else {
        return;
    };
    if !ws
        .tabs
        .document(doc_id)
        .is_some_and(|doc| doc.refers_to(path))
    {
        return;
    }
    ws.git.change_to_show = None;
    let Some(slot) = ws.editors.get(&doc_id).filter(|_| current) else {
        return;
    };
    let editor = slot.state.read(cx);
    // Someone who moved the caret in the meantime keeps their place.
    if editor.cursor() != 0 {
        return;
    }
    let Some(offset) = first_change(&slot.minimap.git_marks(), 0) else {
        return;
    };
    let caret = PreviewCaret::from(editor.text().offset_to_position(offset));
    ws.apply_preview_cursor(doc_id, Some(caret), false, window, cx);
}

#[cfg(test)]
mod tests {
    use super::{GutterChangeKind, first_change};

    #[test]
    fn goes_to_the_first_change() {
        let marks = [
            (GutterChangeKind::Modified, 40..60),
            (GutterChangeKind::Added, 90..120),
        ];
        assert_eq!(first_change(&marks, 0), Some(40));
        assert_eq!(first_change(&marks, 75), Some(40));
    }

    #[test]
    fn a_caret_inside_a_change_stays() {
        let marks = [
            (GutterChangeKind::Modified, 40..60),
            (GutterChangeKind::Deleted, 90..90),
        ];
        assert_eq!(first_change(&marks, 40), None);
        assert_eq!(first_change(&marks, 59), None);
        assert_eq!(first_change(&marks, 90), None);
        assert_eq!(first_change(&marks, 60), Some(40));
    }

    #[test]
    fn a_file_without_changes_stays() {
        assert_eq!(first_change(&[], 0), None);
    }
}
