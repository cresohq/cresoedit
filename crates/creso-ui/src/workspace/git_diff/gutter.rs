//! Background Git gutter marker computation and decoration updates for open editors.

use std::ops::Range;
use std::sync::Arc;

use creso_core::{Document, DocumentId, Rope};
use creso_git::{GutterChangeKind, compute_gutter_marks};
use creso_kit::component::ActiveTheme;
use creso_kit::component::input::GutterDecoration;
use creso_kit::{Context, Window};

use crate::workspace::CresoWorkspace;
use crate::workspace::editor::EditorSlot;

impl CresoWorkspace {
    pub(in crate::workspace) fn refresh_all_editor_gutters(
        &self,
        window: &Window,
        cx: &Context<'_, Self>,
    ) {
        let doc_ids: Vec<DocumentId> = self.tabs.documents().iter().map(Document::id).collect();
        for doc_id in doc_ids {
            self.refresh_editor_gutter_async(doc_id, window, cx);
        }
    }

    pub(in crate::workspace) fn refresh_editor_gutter_async(
        &self,
        doc_id: DocumentId,
        window: &Window,
        cx: &Context<'_, Self>,
    ) {
        let Some(doc) = self.tabs.document(doc_id) else {
            return;
        };
        if doc.text_byte_len() > creso_core::MAX_GUTTER_DIFF_BYTES {
            return;
        }
        let Some(path) = doc.path() else {
            return;
        };
        let Some(repo) = self.git_repo_for_file_path(path) else {
            return;
        };
        let Some(rel_path) = repo.relative_path(path) else {
            return;
        };
        let Some(slot) = self.editors.get(&doc_id) else {
            return;
        };
        let current_rope = slot.state.read(cx).text().clone();
        let target_revision = slot.revision;
        let encoding = doc.encoding();
        let blame_head = slot.git_blame.as_ref().map(|b| Arc::clone(b.head_text()));

        cx.spawn_in(window, async move |this, cx| {
            let computed = cx
                .background_executor()
                .spawn(async move {
                    let head_bytes = repo
                        .head_file_bytes(&rel_path)
                        .inspect_err(|err| {
                            tracing::debug!(%err, "Could not load the change marks of a file");
                        })
                        .ok()
                        .flatten()?;
                    if head_bytes.len() > creso_core::MAX_GUTTER_DIFF_BYTES {
                        return None;
                    }
                    // Decoded like the editor's text, so lines with non-ASCII text compare equal.
                    let head = encoding.decode_lossy(&head_bytes);
                    let shared_head: Arc<str> = match blame_head {
                        Some(existing) if *existing == *head => existing,
                        _ => Arc::<str>::from(head),
                    };
                    let current = current_rope.to_string();
                    let marks = compute_gutter_marks(&shared_head, &current);
                    Some((shared_head, marks))
                })
                .await;

            let _ = this.update_in(cx, |ws, window, cx| {
                let stale = if let Some(slot) = ws.editors.get_mut(&doc_id) {
                    if let Some((head_text, marks)) = computed {
                        slot.head_text = Some(head_text);
                        Self::apply_editor_gutter_marks(slot, marks, cx);
                        slot.revision != target_revision
                    } else {
                        slot.head_text = None;
                        slot.clear_git_marks(cx);
                        false
                    }
                } else {
                    false
                };
                super::first_change::show_requested(ws, doc_id, !stale, window, cx);
                if stale && let Some(slot) = ws.editors.get(&doc_id) {
                    let text = slot.state.read(cx).text().clone();
                    ws.schedule_editor_analysis(
                        doc_id,
                        text,
                        std::time::Duration::ZERO,
                        window,
                        cx,
                    );
                }
            });
        })
        .detach();
    }

    /// Shows `marks` in the gutter, whose editor redraws itself, and the minimap. Returns whether
    /// the minimap's changed.
    pub(in crate::workspace) fn apply_editor_gutter_marks(
        slot: &EditorSlot,
        marks: Vec<creso_git::GutterMark>,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        let minimap_marks: Vec<(GutterChangeKind, Range<usize>)> = marks
            .into_iter()
            .map(|mark| (mark.kind, mark.byte_range))
            .collect();
        slot.git_gutter
            .set(gutter_decorations(&minimap_marks, cx), cx);
        slot.minimap
            .set_git_marks(minimap_marks, slot.state.read(cx).text())
    }

    /// Repaints the Git gutter in the current theme's colors.
    ///
    /// Reuses the marks of the last diff (kept by the minimap), so a theme change neither copies
    /// the buffer nor diffs it again; the next edit's background analysis refreshes the marks.
    pub(in crate::workspace) fn recolor_editor_gutter(
        &self,
        doc_id: DocumentId,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(slot) = self.editors.get(&doc_id) else {
            return;
        };
        let Some(head_text) = slot.head_text.as_deref() else {
            slot.clear_git_marks(cx);
            return;
        };
        if head_text.len() > creso_core::MAX_GUTTER_DIFF_BYTES
            || slot.state.read(cx).text().len() > creso_core::MAX_GUTTER_DIFF_BYTES
        {
            slot.clear_git_marks(cx);
            return;
        }
        let marks = slot.minimap.git_marks();
        slot.git_gutter.set(gutter_decorations(&marks, cx), cx);
    }
}

/// Gutter decorations for Git change marks, in the current theme's colors.
fn gutter_decorations(
    marks: &[(GutterChangeKind, Range<usize>)],
    cx: &creso_kit::App,
) -> Vec<GutterDecoration> {
    let theme = cx.theme();
    marks
        .iter()
        .map(|(kind, range)| {
            let color = match kind {
                GutterChangeKind::Added => theme.success,
                GutterChangeKind::Modified => theme.info,
                GutterChangeKind::Deleted => theme.danger,
            };
            GutterDecoration::new(range.clone()).with_color(color)
        })
        .collect()
}

impl EditorSlot {
    /// Removes the Git change markers from the gutter and the minimap.
    pub(in crate::workspace) fn clear_git_marks(&self, cx: &mut creso_kit::App) {
        self.git_gutter.clear(cx);
        self.minimap.set_git_marks(Vec::new(), &Rope::default());
    }
}
