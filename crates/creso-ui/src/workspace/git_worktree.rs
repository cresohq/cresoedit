//! Protects open editors during Git operations that change the working tree.

mod buffers;
mod stale_docs;

pub(crate) use buffers::{CHANGED_ON_DISK_MESSAGE, accept_open_doc_reload};

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use creso_core::{CoreError, Document, DocumentId, ReloadSpec};
use creso_git::{GitError, GitRepo};
use gpui_kit::component::input::{EditorState, RopeExt as _};
use gpui_kit::{
    AnyWindowHandle, App, BorrowAppContext, Context, EntityId, WeakEntity, Window, point, px,
};

use super::CresoWorkspace;
use crate::app_state::AppState;
use crate::git_panel::GitOperationStatus;
use buffers::{Reload, affected_path, protected_buffer, reconcile_reload, save_block};
use stale_docs::StaleDocs;

/// Reloads editor text from disk without jumping the viewport or caret to the top.
///
/// [`EditorState::set_value`] clears history and resets scroll/selection; this wrapper
/// restores the previous scroll offset and remaps the caret by line/column.
pub(crate) fn set_editor_value_preserving_view(
    editor: &mut EditorState,
    text: &str,
    window: &mut Window,
    cx: &mut Context<'_, EditorState>,
) {
    let scroll_y = editor.scroll_y_f64();
    let scroll_x = editor.scroll_offset().x;
    let selection = editor.selected_range();
    let start = editor.text().offset_to_position(selection.start);
    let end = editor.text().offset_to_position(selection.end);
    let reversed = editor.is_selection_reversed();

    editor.set_value(text, window, cx);

    let start = editor.text().position_to_offset(&start);
    let end = editor.text().position_to_offset(&end);
    editor.set_selected_range_with_direction(start..end, reversed, cx);
    // `set_scroll_y_f64` is authoritative for vertical offset; keep horizontal via scroll_offset.
    editor.set_scroll_offset(point(scroll_x, px(0.0)), cx);
    editor.set_scroll_y_f64(scroll_y, cx);
}

#[derive(Default)]
pub(crate) struct GitWorktreeState {
    pub(crate) root: Option<PathBuf>,
    pub(crate) error: Option<String>,
    pub(super) stale_docs: StaleDocs,
    /// Bumped when a Git worktree mutation starts so in-flight disk reloads are discarded.
    pub(super) reload_epoch: u64,
}

pub(super) enum WorktreeReport {
    Branch(EntityId, String),
    Panel(String),
}

/// How [`CresoWorkspace::run_worktree_action_queued`] handles open tabs with unsaved edits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DirtyBufferPolicy {
    /// Block the Git operation until unsaved edits in affected tabs are saved (checkout, discard, merge).
    BlockDirty,
    /// Allow the Git operation to proceed and only reload clean tabs (Cursor / VS Code pull & sync).
    SkipDirtyReload,
}

type OpenFiles = Vec<(DocumentId, PathBuf, ReloadSpec)>;
type ReloadedFiles = Vec<(DocumentId, PathBuf, Result<Document, CoreError>)>;

struct WorktreeWindow {
    handle: AnyWindowHandle,
    workspace: WeakEntity<CresoWorkspace>,
}

impl WorktreeWindow {
    fn update(
        &self,
        cx: &mut App,
        apply: impl FnOnce(&mut CresoWorkspace, &mut Window, &mut Context<'_, CresoWorkspace>),
    ) {
        let _ = self.handle.update(cx, |_, window, cx| {
            let _ = self.workspace.update(cx, |ws, cx| apply(ws, window, cx));
        });
    }
}

fn load_worktree_files(files: OpenFiles) -> ReloadedFiles {
    files
        .into_iter()
        .map(|(id, path, spec)| {
            let loaded = Document::reload(id, path.clone(), spec);
            (id, path, loaded)
        })
        .collect()
}

impl CresoWorkspace {
    pub(super) fn worktree_save_block(
        &self,
        doc: &Document,
        target: &Path,
        cx: &App,
    ) -> Option<&'static str> {
        save_block(
            doc.path(),
            target,
            cx.global::<AppState>().git_worktree_root.as_deref(),
            self.git.worktree.stale_docs.contains(doc.id()),
        )
    }

    pub(super) fn git_repo_is_busy(&self, cx: &App) -> bool {
        if self.git.worktree.root.is_some() {
            return true;
        }
        let Some(busy_root) = cx.global::<AppState>().git_worktree_root.as_deref() else {
            return false;
        };
        self.has_git_repo(busy_root)
    }

    pub(crate) fn rewind_protected_paths(&self) -> BTreeSet<PathBuf> {
        self.tabs
            .documents()
            .iter()
            .filter(|doc| protected_buffer(doc, &self.saves.running))
            .filter_map(|doc| doc.path().map(Path::to_path_buf))
            .collect()
    }

    pub(crate) fn run_branch_checkout(
        &mut self,
        repo_root: PathBuf,
        success: String,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
        checkout: impl FnOnce(GitRepo) -> Result<(), GitError> + Send + 'static,
    ) {
        if let Some(id) = self.branch_modal_id() {
            self.enqueue_git_user_job(window, cx, move |ws, window, cx| {
                ws.run_worktree_action_queued(
                    &repo_root,
                    tr!("git.git_worktree.switching_branches"),
                    false,
                    WorktreeReport::Branch(id, success),
                    None,
                    DirtyBufferPolicy::BlockDirty,
                    checkout,
                    window,
                    cx,
                );
            });
        }
    }

    pub(super) fn run_git_file_operation(
        &mut self,
        repo_root: PathBuf,
        success: String,
        operation: impl FnOnce(GitRepo) -> Result<(), GitError> + Send + 'static,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.enqueue_git_user_job(window, cx, move |ws, window, cx| {
            ws.run_worktree_action_queued(
                &repo_root,
                tr!("git.git_worktree.updating_working_tree"),
                false,
                WorktreeReport::Panel(success),
                None,
                DirtyBufferPolicy::BlockDirty,
                operation,
                window,
                cx,
            );
        });
    }

    pub(super) fn run_git_discard_operation(
        &mut self,
        repo_root: PathBuf,
        success: String,
        paths: &[String],
        operation: impl FnOnce(GitRepo) -> Result<(), GitError> + Send + 'static,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let paths = paths.to_vec();
        self.enqueue_git_user_job(window, cx, move |ws, window, cx| {
            ws.run_worktree_action_queued(
                &repo_root,
                tr!("git.git_worktree.discarding_changes"),
                false,
                WorktreeReport::Panel(success),
                Some(&paths),
                DirtyBufferPolicy::BlockDirty,
                operation,
                window,
                cx,
            );
        });
    }

    /// Runs a worktree-mutating Git action while the caller already holds the `git_queue` User slot.
    ///
    /// Always calls [`Self::finish_git_queue_step`] on completion or early failure so the queue
    /// never stalls.
    #[expect(
        clippy::too_many_arguments,
        reason = "Internal helper forwarding repo target, progress, remote flag, report target, paths, dirty policy, and closure"
    )]
    pub(super) fn run_worktree_action_queued(
        &mut self,
        repo_root: &Path,
        progress: &'static str,
        is_remote: bool,
        report: WorktreeReport,
        paths: Option<&[String]>,
        dirty_policy: DirtyBufferPolicy,
        operation: impl FnOnce(GitRepo) -> Result<(), GitError> + Send + 'static,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let queue_gen = self.git.queue.generation();
        let Some(repo) = self.git_repo_for_root(repo_root) else {
            self.finish_git_queue_step(queue_gen, window, cx);
            return;
        };
        if cx.global::<AppState>().git_worktree_root.is_some() {
            self.report_worktree_error(
                repo_root,
                &report,
                tr!("git.git_worktree.wait_for_the_current_git_operation").to_owned(),
                cx,
            );
            self.finish_git_queue_step(queue_gen, window, cx);
            return;
        }

        let root = repo.root().to_path_buf();
        let (peers, files) = match self.snapshot_worktree_buffers(&root, paths, dirty_policy, cx) {
            Ok(snapshot) => snapshot,
            Err(error) => {
                self.report_worktree_error(&root, &report, error, cx);
                self.finish_git_queue_step(queue_gen, window, cx);
                return;
            }
        };
        self.git.worktree.error = None;
        self.git.worktree.root = Some(root.clone());
        self.git.worktree.reload_epoch = self.git.worktree.reload_epoch.wrapping_add(1);
        cx.update_global::<AppState, _>(|state, _| state.git_worktree_root = Some(root.clone()));
        if matches!(report, WorktreeReport::Panel(_)) {
            let status = if is_remote {
                GitOperationStatus::running_remote(progress)
            } else {
                GitOperationStatus::running_local(progress)
            };
            self.set_git_operation_status_for_root(&root, Some(status));
        }
        self.preview_request = self.preview_request.wrapping_add(1);
        cx.notify();
        let origin = WorktreeWindow {
            handle: window.window_handle(),
            workspace: cx.weak_entity(),
        };
        cx.spawn(async move |_, cx| {
            let (result, mut reloaded) = cx
                .background_executor()
                .spawn(async move {
                    let result = operation(repo);
                    let reloaded = files
                        .into_iter()
                        .map(load_worktree_files)
                        .collect::<Vec<_>>();
                    (result, reloaded)
                })
                .await;
            cx.update(|cx| {
                cx.update_global::<AppState, _>(|state, _| state.git_worktree_root = None);
                let origin_files = reloaded.pop().unwrap_or_default();
                for (peer, files) in peers.into_iter().zip(reloaded) {
                    peer.update(cx, |ws, window, cx| {
                        ws.apply_worktree_reloads(files, window, cx);
                        ws.refresh_after_worktree(&root, window, cx);
                        cx.notify();
                    });
                }
                origin.update(cx, |ws, window, cx| {
                    ws.apply_worktree_reloads(origin_files, window, cx);
                    ws.finish_worktree_action(queue_gen, &root, report, result, window, cx);
                });
            });
        })
        .detach();
    }

    fn finish_worktree_action(
        &mut self,
        queue_gen: u64,
        root: &Path,
        report: WorktreeReport,
        result: Result<(), GitError>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.git.worktree.root = None;
        if self.refresh_after_worktree(root, window, cx) {
            if matches!(report, WorktreeReport::Panel(_)) {
                self.set_git_operation_status_for_root(root, None);
            }
            match result {
                Ok(()) => self.report_worktree_success(root, report, window, cx),
                Err(error)
                    if error.is_cancelled() && matches!(report, WorktreeReport::Panel(_)) =>
                {
                    self.set_info(tr!("git.shared.cancelled"));
                    self.set_git_operation_status_for_root(
                        root,
                        Some(GitOperationStatus::Cancelled),
                    );
                }
                Err(error) => match report {
                    WorktreeReport::Branch(id, _) if self.branch_modal_id() == Some(id) => {
                        self.git.worktree.error = Some(error.to_string());
                    }
                    WorktreeReport::Branch(..) | WorktreeReport::Panel(_) => {
                        self.present_git_error_for_repo(&error, Some(root.to_path_buf()), cx);
                    }
                },
            }
        }
        self.finish_git_queue_step(queue_gen, window, cx);
        cx.notify();
    }

    fn apply_worktree_reloads(
        &mut self,
        files: ReloadedFiles,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        for (id, path, loaded) in files {
            self.reload_worktree_document(id, &path, loaded, window, cx);
        }
    }

    fn snapshot_worktree_buffers(
        &mut self,
        root: &Path,
        paths: Option<&[String]>,
        dirty_policy: DirtyBufferPolicy,
        cx: &mut Context<'_, Self>,
    ) -> Result<(Vec<WorktreeWindow>, Vec<OpenFiles>), String> {
        let origin_files = self.worktree_open_files(root, paths, dirty_policy, cx)?;
        let mut files = Vec::new();
        let mut peers = Vec::new();
        let windows = cx
            .global::<AppState>()
            .windows
            .iter()
            .filter(|tracked| tracked.window_id != self.window_id)
            .map(|tracked| WorktreeWindow {
                handle: tracked.handle,
                workspace: tracked.workspace.clone(),
            })
            .collect::<Vec<_>>();
        for peer in windows {
            if let Ok(open) = peer.workspace.update(cx, |ws, cx| {
                let open = ws.worktree_open_files(root, paths, dirty_policy, cx)?;
                if !open.is_empty() || ws.has_git_repo(root) {
                    ws.git.worktree.reload_epoch = ws.git.worktree.reload_epoch.wrapping_add(1);
                    ws.preview_request = ws.preview_request.wrapping_add(1);
                }
                Ok::<_, String>(open)
            }) {
                files.push(open?);
                peers.push(peer);
            }
        }
        files.push(origin_files);
        Ok((peers, files))
    }

    fn refresh_after_worktree(
        &mut self,
        root: &Path,
        window: &Window,
        cx: &Context<'_, Self>,
    ) -> bool {
        if !self.has_git_repo(root) {
            return false;
        }
        self.git.clear_active_diff();
        self.refresh_active_project(window, cx);
        true
    }

    fn worktree_open_files(
        &mut self,
        root: &Path,
        paths: Option<&[String]>,
        dirty_policy: DirtyBufferPolicy,
        cx: &Context<'_, Self>,
    ) -> Result<OpenFiles, String> {
        if self
            .git_operation_status_for_root(root)
            .is_some_and(GitOperationStatus::is_running)
        {
            return Err(tr!("git.git_worktree.wait_for_the_current_git_operation").to_owned());
        }
        if !self.saves.running.is_empty() {
            return Err(tr!("git.git_worktree.wait_for_pending_saves_to_finish").to_owned());
        }
        let candidates: Vec<_> = self
            .tabs
            .documents()
            .iter()
            .filter_map(|doc| {
                let path = affected_path(doc, root, paths)?;
                Some((doc.id(), path.to_path_buf()))
            })
            .collect();
        let mut reload_files = Vec::with_capacity(candidates.len());
        for (id, path) in candidates {
            self.sync_editor_to_document(id, cx);
            if let Some(doc) = self
                .tabs
                .document(id)
                .filter(|doc| protected_buffer(doc, &self.saves.running))
            {
                match dirty_policy {
                    DirtyBufferPolicy::BlockDirty => {
                        return Err(tr!(
                            "git.git_worktree.save_your_changes_to_before_continuing",
                            doc = doc.display_name()
                        ));
                    }
                    DirtyBufferPolicy::SkipDirtyReload => {
                        // Cursor / VS Code parity: unsaved tabs do not block pull/sync;
                        // leave the dirty buffer untouched instead of reloading over it.
                        continue;
                    }
                }
            }
            let Some(spec) = self.tabs.document(id).map(Document::reload_spec) else {
                continue;
            };
            reload_files.push((id, path, spec));
        }
        Ok(reload_files)
    }

    /// Reports an operation that could not start: inside the branch modal while it is open,
    /// otherwise in the Git error modal.
    fn report_worktree_error(
        &mut self,
        root: &Path,
        report: &WorktreeReport,
        error: String,
        cx: &mut Context<'_, Self>,
    ) {
        match report {
            WorktreeReport::Branch(id, _) if self.branch_modal_id() == Some(*id) => {
                self.git.worktree.error = Some(error);
                cx.notify();
            }
            WorktreeReport::Panel(_) => {
                // Drop a stale `Cancelled`, but keep the progress of an operation still running.
                if !self
                    .git_operation_status_for_root(root)
                    .is_some_and(GitOperationStatus::is_busy)
                {
                    self.set_git_operation_status_for_root(root, None);
                }
                self.present_git_message_error(error, Some(root.to_path_buf()), cx);
            }
            WorktreeReport::Branch(..) => {
                self.present_git_message_error(error, Some(root.to_path_buf()), cx);
            }
        }
    }

    fn report_worktree_success(
        &mut self,
        root: &Path,
        report: WorktreeReport,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let success = match report {
            WorktreeReport::Branch(id, success) => {
                if self.branch_modal_id() == Some(id) {
                    self.dismiss_modal(window, cx);
                }
                success
            }
            WorktreeReport::Panel(success) => {
                self.set_git_operation_status_for_root(
                    root,
                    Some(GitOperationStatus::Finished(success.clone())),
                );
                success
            }
        };
        if self.git.worktree.stale_docs.is_empty() {
            self.set_info(success);
        } else {
            self.set_error(tr!("git.git_worktree.git_updated_the_working_tree_use"));
        }
    }

    /// Refreshes everything derived from a document's text after it was replaced without edit
    /// events (disk reload, project replace): symbols, URL links, inline blame, Git gutter marks,
    /// bracket colors, color swatches, and every open Markdown preview of it.
    pub(super) fn refresh_after_text_replaced(
        &mut self,
        id: DocumentId,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        // No edit events fired: remap the cached `HEAD` blame, symbols, and links onto the new
        // text, and recompute the gutter marks against `HEAD`, or they keep describing the old text.
        if let Some(slot) = self.editors.get(&id) {
            let text = slot.state.read(cx).text().clone();
            self.schedule_editor_analysis(id, text, std::time::Duration::ZERO, window, cx);
        }
        self.refresh_editor_gutter_async(id, window, cx);
        super::merge_conflicts::text_replaced(self, id, window, cx);
        crate::language_tools::text_replaced(self, id, cx);
        self.reset_bracket_colors(id, cx);
        if self.sync_markdown_previews_for_source(id, cx) {
            cx.notify();
        }
        if let Some(view) = self.extensions.custom_editors.view(id) {
            view.update(cx, super::custom_editor::CustomEditorView::reset_text);
        }
    }

    /// Puts the document's new text (read from disk) into its editor without edit events.
    pub(super) fn show_document_text_from_disk(
        &mut self,
        id: DocumentId,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(text) = self.tabs.document(id).map(Document::text) else {
            return;
        };
        if let Some(slot) = self.editors.get_mut(&id) {
            // Drop HEAD snapshot before set_value so a Change handler cannot paint
            // gutters against the previous branch.
            // Replaced text without edit events: a snippet session cannot follow it.
            slot.snippet_session.borrow_mut().end();
            slot.head_text = None;
            slot.revision = slot.revision.wrapping_add(1);
            slot.synced_revision = slot.revision;
            slot.state.update(cx, |editor, cx| {
                set_editor_value_preserving_view(editor, &text, window, cx);
            });
        }
        if let Some(slot) = self.editors.get(&id) {
            slot.clear_git_marks(cx);
        }
        self.refresh_after_text_replaced(id, window, cx);
    }

    pub(crate) fn reload_worktree_document(
        &mut self,
        id: DocumentId,
        path: &Path,
        loaded: Result<Document, CoreError>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.sync_editor_to_document(id, cx);
        let Some(doc) = self.tabs.document_mut(id) else {
            return;
        };

        // Capture before `loaded` moves into reconcile — raster previews keep an empty rope, so
        // `text_changed` is often false even when pixels changed.
        let drop_image_cache = doc.is_image() || loaded.as_ref().is_ok_and(Document::is_image);
        let is_media = doc.is_media();
        let is_custom = doc.is_custom();
        match reconcile_reload(doc, path, loaded) {
            Reload::Ignore => {}
            Reload::Unchanged => {
                if self.git.worktree.stale_docs.changed_back(id) {
                    self.status
                        .notice
                        .take_if(|notice| CHANGED_ON_DISK_MESSAGE.matches(&notice.message));
                    self.autosave_or_back_up(id, window, cx);
                    cx.notify();
                }
            }
            Reload::Updated { text_changed } => {
                self.git.worktree.stale_docs.remove(id);
                if text_changed {
                    self.show_document_text_from_disk(id, window, cx);
                }
                if drop_image_cache {
                    super::image_viewer::invalidate_path_image_cache(path, cx);
                }
                if is_media {
                    self.reload_video_from_disk(id, cx);
                }
                if is_custom {
                    super::custom_editor::workspace::reload_from_disk(self, id, cx);
                }
                self.note_unsaved_change(id, cx);
            }
            Reload::Close => {
                self.force_close_tab(id, window, cx);
            }
            Reload::Preserve => {
                if is_custom {
                    super::custom_editor::workspace::reload_from_disk(self, id, cx);
                }
                // Autosave leaves the tab alone from now on, so say why.
                if self.git.worktree.stale_docs.mark(id) && self.config.autosave {
                    self.set_error(CHANGED_ON_DISK_MESSAGE.text());
                }
                self.note_unsaved_change(id, cx);
            }
        }
    }
}
