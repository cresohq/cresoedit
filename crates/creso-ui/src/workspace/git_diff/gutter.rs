//! Background Git gutter marker computation and decoration updates for open editors.

use std::sync::Arc;

use creso_core::{Document, DocumentId};
use creso_git::{GutterChangeKind, compute_gutter_marks};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::input::GutterDecoration;
use gpui_kit::{Context, Window};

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
        let blame_head = slot.git_blame.as_ref().map(|b| Arc::clone(b.head_text()));

        cx.spawn_in(window, async move |this, cx| {
            let computed = cx
                .background_executor()
                .spawn(async move {
                    let head = repo.head_file_content(&rel_path).ok().flatten()?;
                    if head.len() > creso_core::MAX_GUTTER_DIFF_BYTES {
                        return None;
                    }
                    let shared_head: Arc<str> = match blame_head {
                        Some(existing) if existing.as_ref() == head => existing,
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

    pub(in crate::workspace) fn apply_editor_gutter_marks(
        slot: &EditorSlot,
        marks: Vec<creso_git::GutterMark>,
        cx: &mut Context<'_, Self>,
    ) {
        let theme = cx.theme();
        let added_color = theme.success;
        let modified_color = theme.info;
        let deleted_color = theme.danger;

        let mut minimap_marks = Vec::with_capacity(marks.len());
        let decorations: Vec<GutterDecoration> = marks
            .into_iter()
            .map(|mark| {
                let color = match mark.kind {
                    GutterChangeKind::Added => added_color,
                    GutterChangeKind::Modified => modified_color,
                    GutterChangeKind::Deleted => deleted_color,
                };
                minimap_marks.push((mark.kind, mark.byte_range.clone()));
                GutterDecoration::new(mark.byte_range).with_color(color)
            })
            .collect();

        slot.git_gutter.set(decorations, cx);
        slot.minimap.set_git_marks(minimap_marks);
    }

    pub(in crate::workspace) fn recompute_editor_gutter_in_memory(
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
        let current_text = slot.state.read(cx).value().to_string();
        let marks = compute_gutter_marks(head_text, &current_text);
        Self::apply_editor_gutter_marks(slot, marks, cx);
    }
}

impl EditorSlot {
    /// Removes the Git change markers from the gutter and the minimap.
    pub(in crate::workspace) fn clear_git_marks(&self, cx: &mut gpui_kit::App) {
        self.git_gutter.clear(cx);
        self.minimap.set_git_marks(Vec::new());
    }
}
