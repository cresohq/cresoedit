//! Staging a file once its last conflict was resolved here and the file is saved.

use std::path::Path;

use creso_core::merge_conflict::scan_conflicts;
use creso_core::{DocumentId, DocumentTextSnapshot, LineEnding, TextEncoding};
use creso_kit::{Context, Window};

use super::listed;
use crate::workspace::CresoWorkspace;
use crate::workspace::git_ops::GitMutationKind;

/// `doc_id` was saved to `target` with the text `snapshot`. Stages exactly that text if the last conflict of
/// the file was resolved with a button or an accepted proposal and no marker is left in it.
pub(crate) fn saved(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    target: &Path,
    (snapshot, line_ending, encoding): (&DocumentTextSnapshot, LineEnding, TextEncoding),
    window: &Window,
    cx: &Context<'_, CresoWorkspace>,
) {
    let Some(conflicts) = ws
        .editors
        .get_mut(&doc_id)
        .and_then(|slot| slot.conflicts.as_mut())
        .filter(|conflicts| conflicts.armed)
    else {
        return;
    };
    conflicts.armed = false;
    let file = conflicts.file.clone();
    let same_file = ws
        .tabs
        .document(doc_id)
        .is_some_and(|doc| doc.path() == Some(target) && file.is_open_as(doc));
    if !same_file {
        // Save As wrote another file.
        return;
    }
    let snapshot = snapshot.clone();
    cx.spawn_in(window, async move |this, cx| {
        let content = cx
            .background_executor()
            .spawn(async move { resolved_content(&snapshot, line_ending, encoding) })
            .await;
        let _ = this.update_in(cx, |ws, window, cx| {
            let Some(content) = content else {
                // Unresolved after all, for example saved right after an undo. A later scan arms
                // the file again if the resolution comes back.
                return;
            };
            let point = listed::merge_point(ws, &file.root);
            if let Some(conflicts) = ws
                .editors
                .get_mut(&doc_id)
                .and_then(|slot| slot.conflicts.as_mut())
                .filter(|conflicts| conflicts.file == file)
            {
                conflicts.staged_at = point;
            }
            ws.run_git_mutation(
                file.root,
                tr!("git.staging.resolved_conflict", path = file.path),
                GitMutationKind::Index,
                None,
                move |repo| repo.stage_resolved(&file.path, &content),
                window,
                cx,
            );
        });
    })
    .detach();
}

/// The file content of `snapshot`, or `None` while a conflict marker is left in it.
fn resolved_content(
    snapshot: &DocumentTextSnapshot,
    line_ending: LineEnding,
    encoding: TextEncoding,
) -> Option<Vec<u8>> {
    if !scan_conflicts(&snapshot.clone().into_string()).is_resolved() {
        return None;
    }
    let mut content = Vec::with_capacity(snapshot.len());
    snapshot
        .write_encoded(line_ending, encoding, &mut content)
        .ok()?;
    Some(content)
}

#[cfg(test)]
mod tests {
    use creso_core::{Document, DocumentId, LanguageId, LineEnding, Rope, TextEncoding};

    use super::resolved_content;

    fn content(text: &str, line_ending: LineEnding) -> Option<Vec<u8>> {
        let mut doc = Document::new_untitled(DocumentId::new(1), 1, LanguageId::PlainText);
        doc.sync_rope(Rope::from_str(text), true);
        resolved_content(&doc.text_snapshot(), line_ending, TextEncoding::default())
    }

    #[test]
    fn a_resolved_file_is_staged_as_it_was_saved() {
        assert_eq!(
            content("a\nb\n", LineEnding::Crlf).as_deref(),
            Some(&b"a\r\nb\r\n"[..])
        );
        // An underlined heading is no conflict.
        assert!(content("Title\n=======\n", LineEnding::Lf).is_some());
    }

    #[test]
    fn a_file_with_markers_is_never_staged() {
        let block = "<<<<<<< a\n1\n=======\n2\n>>>>>>> b\n";
        assert_eq!(content(block, LineEnding::Lf), None);
        assert_eq!(content("a\n<<<<<<< a\n1\n", LineEnding::Lf), None);
        assert_eq!(content("a\n>>>>>>> b\n", LineEnding::Lf), None);
    }
}
