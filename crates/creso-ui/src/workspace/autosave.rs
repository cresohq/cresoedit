//! Keeping edits safe: autosave eligibility and Workspace hooks for disk-backed and extension
//! documents, and the backups of unsaved tabs (see [`super::unsaved`]).

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::Duration;

use creso_core::{AutosaveTiming, BufferBackup, Document, DocumentId, SlotId};
use gpui_kit::{App, Context, Focusable as _, Task, Window};

use crate::actions::ToggleAutosave;
use crate::unsaved_backups::UnsavedBackups;

use super::CresoWorkspace;
use super::documents::open_paths::{OpenKind, open_paths};
use super::documents::read_only::ReadOnlySaves;
use super::session::RestoredTabs;
use super::unsaved::BACKUP_DELAY;
use super::unsaved::plan::{TabContent, backup_due, needs_backup, plan_backup};

/// Documents whose save is still writing to disk, and those edited meanwhile.
#[derive(Default)]
pub(super) struct SaveState {
    /// Dropping a task cancels its delay. No task means this edit awaits focus loss.
    pending: HashMap<DocumentId, Option<Task<()>>>,
    /// Documents with a save writing to disk.
    pub(super) running: HashSet<DocumentId>,
    /// Documents edited while their save ran: Instant autosave saves them again afterwards.
    pub(super) resave_needed: HashSet<DocumentId>,
    /// Documents whose save waits until their project folder is renamed.
    pub(super) held: HashSet<DocumentId>,
    /// Answers to "overwrite the read-only file?" per document.
    pub(super) read_only: ReadOnlySaves,
}

impl SaveState {
    pub(super) fn cancel_pending(&mut self, doc_id: DocumentId) {
        self.pending.remove(&doc_id);
    }

    pub(super) fn is_pending(&self, doc_id: DocumentId) -> bool {
        self.pending.contains_key(&doc_id)
    }

    /// Forgets `doc_id` (its tab closed or was unloaded).
    pub(super) fn forget(&mut self, doc_id: DocumentId) {
        self.cancel_pending(doc_id);
        self.running.remove(&doc_id);
        self.resave_needed.remove(&doc_id);
        self.held.remove(&doc_id);
        self.read_only.forget(doc_id);
    }
}

/// An edit can reach the workspace after the editor has already lost focus. Waiting for
/// another blur would strand the edit. The other modes never need to inspect focus.
fn trigger(timing: AutosaveTiming, focused: impl FnOnce() -> bool) -> AutosaveTiming {
    if timing == AutosaveTiming::FocusLoss && !focused() {
        AutosaveTiming::Immediate
    } else {
        timing
    }
}

/// Whether instant autosave can persist this document without a save dialog.
///
/// Extension providers (e.g. Joplin) have no filesystem path but still support
/// programmatic save, so they must follow the IDE autosave setting.
pub(crate) const fn document_is_autosaveable(has_path: bool, is_extension_document: bool) -> bool {
    has_path || is_extension_document
}

impl CresoWorkspace {
    /// Returns whether the unsaved indicator dot should be shown for `doc`.
    ///
    /// Suppressed for disk-backed and extension documents while instant autosave is enabled so
    /// the dot does not flicker on every keystroke while the background save is in flight.
    pub(crate) fn show_dirty_indicator(&self, doc: &Document) -> bool {
        doc.is_dirty()
            && (self.config.autosave_timing != AutosaveTiming::Immediate
                || !self.autosave_covers(doc))
    }

    /// Whether autosave saves `doc` by itself. Extension editor tabs are saved only with
    /// ⌘S or Save As…, and so is a tab whose read-only file the user chose not to overwrite. A
    /// tab whose file another program changed can only be saved elsewhere.
    pub(super) fn autosave_covers(&self, doc: &Document) -> bool {
        self.config.autosave
            && !doc.has_viewer_edits()
            && document_is_autosaveable(
                doc.path().is_some(),
                self.extensions.has_document(doc.id()),
            )
            && !self.saves.read_only.autosave_paused(doc.id(), doc.path())
            && !self.git.worktree.stale_docs.contains(doc.id())
    }

    /// Whether the tab of `doc_id` shows the unsaved indicator dot (see
    /// [`Self::show_dirty_indicator`]). `false` for unknown documents.
    pub(super) fn dirty_indicator_shown(&self, doc_id: DocumentId) -> bool {
        self.tabs
            .document(doc_id)
            .is_some_and(|doc| self.show_dirty_indicator(doc))
    }

    /// The label of `doc` in a pane's open-tabs menu, with the unsaved dot the tab shows.
    pub(crate) fn open_tabs_menu_label(&self, doc: &Document) -> String {
        let dot = if self.show_dirty_indicator(doc) {
            " •"
        } else {
            ""
        };
        format!("{}{dot}", doc.display_name())
    }

    /// Waiting for an autosave still counts as unsaved for the backup writer.
    pub(super) fn autosave_or_back_up(
        &mut self,
        doc_id: DocumentId,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.schedule_autosave(doc_id, window, cx);
        self.note_unsaved_change(doc_id, cx);
    }

    fn schedule_autosave(
        &mut self,
        doc_id: DocumentId,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        if !self.config.autosave || !self.autosave_due(doc_id) {
            self.saves.cancel_pending(doc_id);
            return;
        }

        let timing = trigger(self.config.autosave_timing, || {
            window.is_window_active()
                && self
                    .editors
                    .get(&doc_id)
                    .is_some_and(|slot| slot.state.read(cx).focus_handle(cx).is_focused(window))
        });
        match timing {
            AutosaveTiming::AfterDelay => {
                let task = cx.spawn_in(window, async move |this, cx| {
                    cx.background_executor().timer(Duration::from_secs(1)).await;
                    let _ = this.update_in(cx, |ws, window, cx| {
                        ws.flush_pending_autosave(doc_id, window, cx);
                    });
                });
                self.saves.pending.insert(doc_id, Some(task));
            }
            AutosaveTiming::FocusLoss => {
                self.saves.pending.insert(doc_id, None);
            }
            AutosaveTiming::Immediate => {
                self.autosave_now(doc_id, window, cx);
            }
        }
    }

    fn autosave_due(&self, doc_id: DocumentId) -> bool {
        self.tabs
            .document(doc_id)
            .is_some_and(|doc| doc.is_dirty() && self.autosave_covers(doc))
    }

    fn autosave_now(&mut self, doc_id: DocumentId, window: &Window, cx: &mut Context<'_, Self>) {
        if self.saves.running.contains(&doc_id) {
            self.saves.resave_needed.insert(doc_id);
        } else {
            self.save_document(doc_id, false, window, cx);
        }
    }

    fn flush_pending_autosave(
        &mut self,
        doc_id: DocumentId,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.saves.pending.remove(&doc_id).is_some() && self.autosave_due(doc_id) {
            self.autosave_now(doc_id, window, cx);
        }
    }

    pub(super) fn autosave_on_blur(
        &mut self,
        doc_id: DocumentId,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.config.autosave_timing == AutosaveTiming::FocusLoss {
            self.flush_pending_autosave(doc_id, window, cx);
        }
    }

    pub(super) fn autosave_on_deactivation(&mut self, window: &Window, cx: &mut Context<'_, Self>) {
        if self.config.autosave_timing == AutosaveTiming::FocusLoss {
            for id in std::mem::take(&mut self.saves.pending).into_keys() {
                if self.autosave_due(id) {
                    self.autosave_now(id, window, cx);
                }
            }
        }
    }

    /// Call after an autosave setting changed: every unsaved tab follows the new settings, also
    /// one edited while autosave was off (autosave hides its unsaved dot from now on).
    pub(super) fn reschedule_autosaves(&mut self, window: &Window, cx: &mut Context<'_, Self>) {
        self.saves.pending.clear();
        if !self.config.autosave {
            return;
        }
        let unsaved: Vec<DocumentId> = self
            .tabs
            .documents()
            .iter()
            .filter(|doc| doc.is_dirty())
            .map(Document::id)
            .collect();
        for id in unsaved {
            self.schedule_autosave(id, window, cx);
        }
    }

    pub(crate) fn set_autosave_timing(
        &mut self,
        timing: AutosaveTiming,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.config.autosave_timing != timing {
            self.config.autosave_timing = timing;
            self.reschedule_autosaves(window, cx);
            self.persist_config_async(cx);
            cx.notify();
        }
    }

    pub(crate) fn toggle_autosave(&mut self, window: &Window, cx: &mut Context<'_, Self>) {
        self.config.autosave = !self.config.autosave;
        self.reschedule_autosaves(window, cx);
        self.persist_config_async(cx);
        self.set_info(if self.config.autosave {
            tr!("workspace.autosave.autosave_on")
        } else {
            tr!("workspace.autosave.autosave_off")
        });
        cx.notify();
    }

    pub(super) fn on_toggle_autosave(
        &mut self,
        _: &ToggleAutosave,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.toggle_autosave(window, cx);
    }

    pub(super) fn tab_content(&self, doc: &Document) -> TabContent {
        if self.markdown_previews.contains_key(&doc.id()) {
            TabContent::Preview
        } else if self.extensions.has_document(doc.id()) {
            TabContent::Extension
        } else if doc.can_edit_text() {
            TabContent::Text
        } else {
            TabContent::Viewer
        }
    }

    fn buffer_needs_backup(&self, doc: &Document) -> bool {
        needs_backup(doc.is_dirty(), self.tab_content(doc))
    }

    /// Call after the text or saved state of `doc_id` changed: schedules a backup when one is
    /// due. Costs two set lookups when not.
    pub(super) fn note_unsaved_change(&mut self, doc_id: DocumentId, cx: &Context<'_, Self>) {
        let needs = self
            .tabs
            .document(doc_id)
            .is_some_and(|doc| self.buffer_needs_backup(doc));
        let backed_up = self.unsaved.written.contains(&doc_id);
        if backed_up {
            self.unsaved.changed.insert(doc_id);
        }
        if backup_due(needs, self.saves.running.contains(&doc_id), backed_up) {
            self.schedule_unsaved_backup(cx);
        }
    }

    /// Call after the tab of `doc_id` closed: its backup goes with the next write.
    pub(super) fn forget_unsaved(&mut self, doc_id: DocumentId, cx: &Context<'_, Self>) {
        self.unsaved.changed.remove(&doc_id);
        if self.unsaved.written.contains(&doc_id) {
            self.schedule_unsaved_backup(cx);
        }
    }

    fn schedule_unsaved_backup(&mut self, cx: &Context<'_, Self>) {
        if self.unsaved.timer.is_some() {
            return;
        }
        self.unsaved.timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(BACKUP_DELAY).await;
            let _ = this.update(cx, |ws, cx| {
                ws.unsaved.timer = None;
                ws.back_up_unsaved(false, cx);
            });
        }));
    }

    /// Takes every editor's latest text into its document, also edits whose change event has
    /// not arrived yet, and marks backed-up buffers that changed this way.
    pub(super) fn sync_editors_for_backup(&mut self, cx: &App) {
        let pending: Vec<DocumentId> = self
            .editors
            .iter()
            .filter(|(_, slot)| {
                slot.synced_revision != slot.revision || slot.pending_change.is_pending()
            })
            .map(|(id, _)| *id)
            .collect();
        for id in pending {
            self.sync_editor_to_document(id, cx);
            if self.unsaved.written.contains(&id) {
                self.unsaved.changed.insert(id);
            }
        }
    }

    /// Hands the unsaved buffers that changed to the backup writer. With `final_flush` (window
    /// close, quit) every editor's latest text is taken first.
    pub(crate) fn back_up_unsaved(&mut self, final_flush: bool, cx: &App) {
        if final_flush {
            self.unsaved.timer = None;
            self.sync_editors_for_backup(cx);
        }
        let needs: Vec<DocumentId> = self
            .tabs
            .documents()
            .iter()
            .filter(|doc| self.buffer_needs_backup(doc))
            .map(Document::id)
            .collect();
        let tracker = &self.unsaved;
        let Some(planned) = plan_backup(
            needs,
            &tracker.written,
            &tracker.changed,
            !tracker.adopted.is_empty(),
        ) else {
            return;
        };
        let buffers: Vec<BufferBackup> = planned
            .iter()
            .filter_map(|buffer| {
                let doc = self.tabs.document(buffer.id)?;
                let mut backup = BufferBackup::of(doc, buffer.key.clone(), buffer.text_changed);
                backup.changed_on_disk = self.git.worktree.stale_docs.contains(buffer.id);
                Some(backup)
            })
            .collect();
        let tracker = &mut self.unsaved;
        let slot = tracker.slot.get_or_insert_with(SlotId::generate).clone();
        tracker.written = planned.iter().map(|buffer| buffer.id).collect();
        tracker.changed.clear();
        let remove = std::mem::take(&mut tracker.adopted);
        UnsavedBackups::sync(slot, tracker.project.clone(), buffers, remove, cx);
    }

    /// Backs up the unsaved tabs a last time and lets other windows adopt them (the window
    /// closes or leaves its project).
    pub(crate) fn release_unsaved(&mut self, cx: &App) {
        self.back_up_unsaved(true, cx);
        let tracker = &mut self.unsaved;
        tracker.timer = None;
        tracker.written.clear();
        tracker.changed.clear();
        if let Some(slot) = tracker.slot.take() {
            UnsavedBackups::release(slot, cx);
        }
    }

    /// Leaves the current project for `root` before its tabs are replaced. The unsaved tabs of
    /// a project stay backed up for when it opens again; those of a window without a project
    /// are returned to move into the new project.
    pub(super) fn leave_unsaved_scope(&mut self, root: &Path, cx: &App) -> Vec<Document> {
        let carried = if self.unsaved.project.is_some() {
            self.release_unsaved(cx);
            Vec::new()
        } else {
            // Bring the slot up to date (closed or saved tabs leave it), then move it along.
            // The buffers get new ids, so every text is written again.
            self.back_up_unsaved(true, cx);
            self.unsaved.written.clear();
            self.unsaved.changed.clear();
            self.tabs
                .documents()
                .iter()
                .filter(|doc| self.buffer_needs_backup(doc))
                .cloned()
                .collect()
        };
        self.unsaved.project = Some(root.to_path_buf());
        carried
    }

    /// Opens the buffers [`Self::leave_unsaved_scope`] carried over as tabs again.
    pub(super) fn reopen_carried_buffers(
        &mut self,
        carried: Vec<Document>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        for doc in carried {
            let id = self.register_doc_in_focused_pane(doc, false, false, window, cx);
            self.note_unsaved_change(id, cx);
        }
    }

    /// Takes over the adopted `slots`: they are removed with the next backup, which now holds
    /// their buffers.
    pub(super) fn adopt_unsaved_slots(&mut self, slots: Vec<SlotId>, cx: &Context<'_, Self>) {
        if slots.is_empty() {
            return;
        }
        self.unsaved.adopted.extend(slots);
        self.schedule_unsaved_backup(cx);
    }

    /// Whether a save of this window is still writing to disk.
    pub(crate) fn has_running_saves(&self) -> bool {
        !self.saves.running.is_empty()
    }

    /// Replaces the tabs with the project `root`'s: its saved `restore` tabs and the unsaved tabs
    /// backed up for it. Unsaved tabs of the previous project stay backed up for it; those of a
    /// window without a project move into `root`. Launch files that waited for the window's
    /// last session open after them.
    pub(super) fn restore_workspace_editor_tabs(
        &mut self,
        root: &Path,
        restore: RestoredTabs,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let carried = self.leave_unsaved_scope(root, cx);
        self.unload_workspace_editor_tabs();
        self.reopen_carried_buffers(carried, window, cx);
        let unsaved = UnsavedBackups::adopt(Some(root.to_path_buf()), cx);
        if restore.is_empty() {
            self.pending_restore.tabs.clear();
            self.reveal_active_document_in_sidebar(cx);
        }
        open_paths(restore, OpenKind::Session, unsaved, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use creso_core::{AutosaveTiming, Document, DocumentId, LineEnding};

    use super::document_is_autosaveable;
    use crate::workspace::unsaved::plan::{TabContent, backup_due, needs_backup};

    #[test]
    fn focus_loss_waits_only_for_a_focused_editor() {
        use AutosaveTiming::{AfterDelay, FocusLoss, Immediate};
        assert_eq!(super::trigger(FocusLoss, || false), Immediate);
        assert_eq!(super::trigger(FocusLoss, || true), FocusLoss);
        for timing in [Immediate, AfterDelay] {
            let mut checked = false;
            assert_eq!(
                super::trigger(timing, || {
                    checked = true;
                    true
                }),
                timing
            );
            assert!(!checked);
        }
    }

    #[test]
    fn pending_autosaves_are_removed_per_document_on_close_or_explicit_save() {
        let mut saves = super::SaveState::default();
        let first = DocumentId::new(1);
        let second = DocumentId::new(2);
        saves.pending.insert(first, None);
        saves.pending.insert(second, None);
        saves.forget(first);
        assert!(!saves.is_pending(first));
        assert!(saves.is_pending(second));
        saves.cancel_pending(second);
        assert!(!saves.is_pending(second));
    }

    #[test]
    fn autosave_covers_paths_and_extension_documents() {
        assert!(document_is_autosaveable(true, false));
        assert!(document_is_autosaveable(false, true));
        assert!(document_is_autosaveable(true, true));
        assert!(!document_is_autosaveable(false, false));
    }

    #[test]
    fn dirty_indicator_suppressed_when_autosave_covers_document() {
        // Mirrors `show_dirty_indicator`: dirty && !(autosave && autosaveable).
        let cases = [
            (true, false, false, true, true),
            (true, true, false, true, false),
            (true, true, true, false, false),
            (true, true, false, false, true),
            (false, true, false, true, false),
        ];
        for (is_dirty, autosave, has_path, is_extension, expect_dot) in cases {
            let covers = autosave && document_is_autosaveable(has_path, is_extension);
            assert_eq!(is_dirty && !covers, expect_dot);
        }
    }

    #[test]
    fn toggling_line_ending_marks_dirty_and_requires_save_or_backup() {
        let mut doc = Document::new_at_path(DocumentId::new(1), PathBuf::from("/tmp/sample.txt"));
        doc.sync_content("line1\nline2\n");
        let snapshot = doc.text_snapshot();
        doc.mark_saved_snapshot(snapshot, LineEnding::Lf, doc.encoding());
        assert_eq!(doc.line_ending(), LineEnding::Lf);
        assert!(!doc.is_dirty());

        doc.toggle_line_ending();
        assert_eq!(doc.line_ending(), LineEnding::Crlf);
        assert!(doc.is_dirty());
        assert_eq!(
            doc.text_snapshot()
                .encoded_len(doc.line_ending(), doc.encoding()),
            "line1\r\nline2\r\n".len()
        );

        // With autosave off, a backup is due and the dirty indicator is shown.
        let needs = needs_backup(doc.is_dirty(), TabContent::Text);
        assert!(backup_due(needs, false, false));
    }
}
