//! One custom editor tab: opens its file through the extension, fetches the visible rows in
//! pages on the background executor, and sends input one request at a time.

use std::path::PathBuf;
use std::sync::Arc;

use creso_core::DocumentId;
use creso_extensions::ExtensionError;
use creso_extensions::editors::{
    Effect, ExtensionEditors, Input, Layout, OpenDocument, Recovery, Selection,
};
use creso_kit::{ClipboardItem, Context, EventEmitter, FocusHandle, Focusable, SharedString};

use super::model::{PAGE, RowCache};
use super::queue::{Operation, Queue, SaveTarget};

/// [`PAGE`] as the request's row count.
const ROWS_PER_REQUEST: u32 = 64;
const _: () = assert!(ROWS_PER_REQUEST as u64 == PAGE);

/// What a custom editor tab tells the workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CustomEditorEvent {
    ApplyText,
    ShowText,
    SaveText(bool),
    CloseTab(creso_core::PaneId),
    /// The unsaved-changes state changed.
    DirtyChanged(bool),
    /// A save finished; `stamp` is the written file's size and modification time.
    Saved {
        path: PathBuf,
        stamp: Option<(u64, std::time::SystemTime)>,
        close_after: bool,
    },
    /// A save failed; the edits are kept.
    SaveFailed(String),
    /// A short message for the status bar.
    Message(String),
}

/// Lifecycle of the file in the tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Phase {
    /// Opens when first drawn.
    Idle,
    Opening,
    Open,
    Failed(SharedString),
}

pub(crate) struct CustomEditorView {
    pub(super) doc_id: DocumentId,
    pub(super) path: PathBuf,
    /// The path the extension's document was opened at or last written to. An Explorer rename
    /// moves only `path`; a reload then opens the file under its new name.
    known_path: PathBuf,
    pub(super) focus: FocusHandle,
    pub(super) editors: Arc<ExtensionEditors>,
    pub(super) editor: String,
    pub(super) phase: Phase,
    pub(super) document: Option<Arc<OpenDocument>>,
    pub(super) recovery: Option<Recovery>,
    pub(super) available: bool,
    opening: u64,
    stopping: Option<String>,
    pub(super) deferred_close: Option<creso_core::PaneId>,
    pub(super) text: Option<super::text::TextBinding>,
    pub(super) layout: Layout,
    pub(super) cache: RowCache,
    /// Tiles, zoom and scroll of a canvas editor; `None` for a grid.
    pub(super) canvas: Option<super::canvas::CanvasState>,
    pub(super) selection: Selection,
    /// First visible row.
    pub(super) top: u64,
    pub(super) columns: std::ops::Range<usize>,
    /// Rows' area (x, y, width, height) from the last frame.
    pub(super) viewport: [f32; 4],
    pub(super) drag: Option<super::input::Drag>,
    pub(super) scroll_remainder: f32,
    pub(super) char_width: Option<(SharedString, f32)>,
    pub(super) dirty: bool,
    /// File size and modification time when it was opened or last saved.
    stamp: Option<(u64, std::time::SystemTime)>,
    pub(super) queue: Queue,
    pub(super) prompt: Option<super::prompt::OpenPrompt>,
    /// The last cell a drag reported (reset by a click).
    pub(super) last_drag: Option<creso_extensions::editors::Cell>,
}

impl EventEmitter<CustomEditorEvent> for CustomEditorView {}

impl Focusable for CustomEditorView {
    fn focus_handle(&self, _: &creso_kit::App) -> FocusHandle {
        self.focus.clone()
    }
}

/// Size and modification time of `path`. Blocking.
#[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
fn stamp_of(path: &std::path::Path) -> Option<(u64, std::time::SystemTime)> {
    let metadata = std::fs::metadata(path).ok()?;
    Some((metadata.len(), metadata.modified().ok()?))
}

/// Reads the file again. After a rename the extension still knows the old name, so the file is
/// opened under its new one instead. Blocking.
fn read_again(
    document: &OpenDocument,
    renamed: Option<(Arc<ExtensionEditors>, String)>,
    path: &std::path::Path,
) -> Result<(Option<OpenDocument>, Layout), ExtensionError> {
    match renamed {
        Some((editors, editor)) => editors
            .open(&editor, &path.to_string_lossy())
            .map(|(document, layout)| (Some(document), layout)),
        None => Ok((None, document.reload()?)),
    }
}

impl CustomEditorView {
    pub(crate) fn new(
        doc_id: DocumentId,
        path: PathBuf,
        editors: Arc<ExtensionEditors>,
        editor: String,
        cx: &Context<'_, Self>,
    ) -> Self {
        Self {
            doc_id,
            known_path: path.clone(),
            path,
            focus: cx.focus_handle(),
            editors,
            editor,
            phase: Phase::Idle,
            document: None,
            recovery: None,
            available: true,
            opening: 0,
            stopping: None,
            deferred_close: None,
            text: None,
            layout: Layout::default(),
            cache: RowCache::default(),
            canvas: None,
            selection: Selection::default(),
            top: 0,
            columns: 0..0,
            viewport: [0.0; 4],
            drag: None,
            scroll_remainder: 0.0,
            char_width: None,
            dirty: false,
            stamp: None,
            queue: Queue::default(),
            prompt: None,
            last_drag: None,
        }
    }

    pub(crate) fn path(&self) -> &std::path::Path {
        &self.path
    }

    pub(crate) const fn is_loaded(&self) -> bool {
        self.document.is_some()
    }

    pub(crate) fn extension_id(&self) -> &str {
        self.editors.extension_id()
    }

    /// Opens the file through the extension (called on first draw).
    pub(super) fn start_open(&mut self, cx: &Context<'_, Self>) {
        let retry = matches!(self.phase, Phase::Failed(_));
        if !self.available || (self.dirty && self.recovery.is_none()) {
            return;
        }
        let recovery = self.recovery.clone().filter(|_| self.dirty);
        self.opening = self.opening.wrapping_add(1);
        let opening = self.opening;
        self.phase = Phase::Opening;
        let editors = Arc::clone(&self.editors);
        let editor = self.editor.clone();
        let path = self.path.clone();
        let shared = self.text.is_some();
        cx.spawn(async move |this, cx| {
            let opened = cx
                .background_executor()
                .spawn(async move {
                    let stamp = if shared { None } else { stamp_of(&path) };
                    let name = path.to_string_lossy();
                    let opened = if retry {
                        editors.reopen(&editor, &name, recovery.as_ref())
                    } else {
                        editors.open(&editor, &name)
                    };
                    opened.map(|(document, layout)| (document, layout, stamp, path))
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                if view.phase != Phase::Opening || view.opening != opening {
                    // Stopped while opening (the extension was turned off): drop the document.
                    return;
                }
                match opened {
                    Ok((document, layout, stamp, path)) => {
                        view.known_path = path;
                        view.watch_end(&document, cx);
                        view.recovery = document.recovery();
                        view.document = Some(Arc::new(document));
                        view.stamp = stamp;
                        view.apply_layout(layout, cx);
                        if retry {
                            view.reveal_cursor();
                        }
                        if retry && shared {
                            view.reset_text(cx);
                            return;
                        }
                        if !view.sync_text(cx) {
                            view.phase = Phase::Open;
                        }
                    }
                    Err(error) => {
                        view.phase = Phase::Failed(
                            tr!("extensions.custom_editor.could_not_open", error).into(),
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn apply_layout(&mut self, layout: Layout, cx: &mut Context<'_, Self>) {
        self.selection = layout.cursor;
        self.set_dirty(layout.dirty, cx);
        self.layout = layout;
        self.cache
            .invalidate(creso_extensions::editors::Changed::All);
        self.sync_canvas_layout(cx);
        // Opened or read again: every tile is redrawn and the overlays start empty.
        let reset = creso_extensions::editors::CanvasUpdate::new().with_overlays(Vec::new());
        self.apply_canvas_effect(creso_extensions::editors::Changed::All, Some(reset), cx);
        self.clamp_top();
    }

    fn set_dirty(&mut self, dirty: bool, cx: &mut Context<'_, Self>) {
        if self.text.is_none() && self.dirty != dirty {
            self.dirty = dirty;
            cx.emit(CustomEditorEvent::DirtyChanged(dirty));
        }
    }

    fn watch_end(&self, document: &OpenDocument, cx: &Context<'_, Self>) {
        let end = document.watch_end();
        let opening = self.opening;
        cx.spawn(async move |this, cx| {
            let _ = end.recv().await;
            let _ = this.update(cx, |view, cx| {
                if view.opening == opening && view.document.is_some() && view.stopping.is_none() {
                    let reason = view
                        .document
                        .as_ref()
                        .and_then(|document| document.limit_notice())
                        .map_or_else(
                            || {
                                tr!("extensions.custom_editor.the_editor_extension_stopped")
                                    .to_owned()
                            },
                            |notice| {
                                tr!(
                                    "extensions.custom_editor.the_editor_extension_was_stopped",
                                    notice
                                )
                            },
                        );
                    view.request_stop(&reason, cx);
                }
            });
        })
        .detach();
    }

    /// Let the in-flight response set the final dirty flag before offering recovery.
    pub(super) fn request_stop(&mut self, reason: &str, cx: &mut Context<'_, Self>) {
        if self.queue.running {
            self.stopping = Some(reason.into());
        } else {
            self.stop(reason, cx);
        }
    }

    pub(crate) fn stop(&mut self, reason: &str, cx: &mut Context<'_, Self>) {
        self.stopping = None;
        self.document = None;
        self.queue = Queue::default();
        self.prompt = None;
        self.drag = None;
        self.last_drag = None;
        self.deferred_close = None;
        if let Some(canvas) = self.canvas.as_mut() {
            // Holding the document would keep its handle and process alive.
            canvas.source = None;
            canvas.pressed = None;
        }
        self.phase = Phase::Failed(reason.to_owned().into());
        cx.notify();
    }

    pub(super) fn clamp_top(&mut self) {
        let max = self.layout.rows.saturating_sub(self.visible_rows());
        self.top = self.top.min(max);
    }

    /// Scrolls so the cursor row is visible.
    pub(super) fn reveal_cursor(&mut self) {
        let row = self.selection.cursor.row;
        let visible = self.visible_rows();
        if row < self.top {
            self.top = row;
        } else if row >= self.top + visible {
            self.top = row + 1 - visible;
        }
        self.clamp_top();
    }

    /// Fetches changed rows that stay cached, and puts them in place when they arrive.
    fn refetch_rows(&self, ranges: Vec<std::ops::Range<u64>>, cx: &Context<'_, Self>) {
        let Some(document) = self.document.clone() else {
            return;
        };
        let revision = self.cache.revision();
        for range in ranges {
            let document = Arc::clone(&document);
            let count = u32::try_from(range.end - range.start).unwrap_or(ROWS_PER_REQUEST);
            cx.spawn(async move |this, cx| {
                let rows = cx
                    .background_executor()
                    .spawn(async move { document.rows(range.start, count) })
                    .await;
                let _ = this.update(cx, |view, cx| match rows {
                    Ok(rows) => {
                        if view.cache.patch(range.start, revision, rows.rows) {
                            cx.notify();
                        }
                    }
                    Err(error) => tracing::debug!(%error, "custom editor rows failed"),
                });
            })
            .detach();
        }
    }

    /// Requests the pages around the visible rows that are not cached yet.
    pub(super) fn fetch_visible(&mut self, cx: &Context<'_, Self>) {
        let Some(document) = self.document.clone() else {
            return;
        };
        let visible = self.top..self.top.saturating_add(self.visible_rows() + 1);
        let pages = self.cache.missing(visible, self.layout.rows);
        let revision = self.cache.revision();
        for page in pages {
            let document = Arc::clone(&document);
            // A short answer asks the host to continue, so stop at the known last row.
            let start = page * PAGE;
            let count = u32::try_from(self.layout.rows.saturating_sub(start).min(PAGE))
                .unwrap_or(ROWS_PER_REQUEST);
            cx.spawn(async move |this, cx| {
                let rows = cx
                    .background_executor()
                    .spawn(async move { document.rows(start, count) })
                    .await;
                let _ = this.update(cx, |view, cx| match rows {
                    Ok(rows) => {
                        if view.cache.insert(page, revision, rows.rows) {
                            cx.notify();
                        }
                    }
                    Err(error) => {
                        view.cache.failed(page, revision);
                        tracing::debug!(%error, page, "custom editor rows failed");
                    }
                });
            })
            .detach();
        }
    }

    /// Queues `input` for the extension; inputs are applied in order, one at a time.
    pub(super) fn send(&mut self, input: Input, cx: &mut Context<'_, Self>) {
        if self.document.is_none() {
            return;
        }
        let operation = if !self.layout.own_navigation || self.text.is_some() {
            Operation::At(input, self.selection)
        } else {
            Operation::Edit(input)
        };
        if !self.queue.push(operation) {
            cx.emit(CustomEditorEvent::Message(
                tr!("extensions.custom_editor.editor_busy_input_skipped").into(),
            ));
            return;
        }
        self.next_input(cx);
    }

    /// Tells an extension that moves its own cursor where a drag went. A drag waiting in the
    /// queue is replaced, so fast drags do not pile up.
    pub(super) fn send_drag(
        &mut self,
        cell: creso_extensions::editors::Cell,
        cx: &mut Context<'_, Self>,
    ) {
        if self.last_drag != Some(cell) {
            self.send(Input::drag(cell), cx);
        }
        self.last_drag = Some(cell);
    }

    /// Tells the extension where the cursor went. A move waiting in the queue already
    /// carries the newest selection, so moves do not pile up.
    pub(super) fn send_selection(&mut self, cx: &mut Context<'_, Self>) {
        self.send(Input::Select, cx);
    }

    pub(super) fn next_input(&mut self, cx: &mut Context<'_, Self>) {
        if !self.queue.running
            && let Some(reason) = self.stopping.take()
        {
            self.stop(&reason, cx);
            self.flush_actions(cx);
            return;
        }
        if self.queue.running || self.sync_text(cx) {
            return;
        }
        let Some(document) = self.document.clone() else {
            return;
        };
        let (input, selection) = match self.queue.start(self.dirty) {
            Some(Operation::Save(target, close)) => return self.write(document, target, close, cx),
            Some(Operation::Reload) => return self.reload(document, cx),
            Some(Operation::Edit(input)) => (input, self.selection),
            Some(Operation::At(input, selection)) => (input, selection),
            // Coalesce scrolling while an input is in flight. Its reply may
            // already cover the new page, or turn off tracking altogether.
            None if self
                .canvas
                .as_mut()
                .is_some_and(super::canvas::CanvasState::take_view_change) =>
            {
                self.queue.running = true;
                (Input::Select, self.selection)
            }
            None => return self.flush_actions(cx),
        };
        let prompt_id = match &input {
            Input::Submit { id, .. } => Some(id.clone()),
            _ => None,
        };
        if self.text.is_some() && matches!(input, Input::Undo | Input::Redo) {
            self.apply_history(matches!(input, Input::Redo), cx);
            return;
        }
        let visible_rows = u32::try_from(self.visible_rows()).unwrap_or(u32::MAX);
        let view_page = self.canvas.as_mut().and_then(|state| {
            state.input_page = state.view_page();
            state.input_page
        });
        cx.spawn(async move |this, cx| {
            let effect =
                cx.background_executor()
                    .spawn(async move {
                        document.input_on_page(input, selection, visible_rows, view_page)
                    })
                    .await;
            let _ = this.update(cx, |view, cx| {
                if view.document.is_none() {
                    return;
                }
                match effect {
                    Ok(mut effect) => {
                        if prompt_id.as_ref() != view.prompt.as_ref().map(|open| &open.tool) {
                            effect.prompt_message = None;
                        }
                        if view.selection != selection {
                            // The user moved the cursor meanwhile; that move wins.
                            effect.selection = None;
                        }
                        if effect.transaction.is_some() {
                            view.propose(effect, cx);
                            return;
                        }
                        view.apply_effect(effect, cx);
                    }
                    Err(error) => cx.emit(CustomEditorEvent::Message(error.to_string())),
                }
                view.queue.finish();
                view.next_input(cx);
            });
        })
        .detach();
    }

    pub(super) fn apply_effect(&mut self, effect: Effect, cx: &mut Context<'_, Self>) {
        let changed = super::model::changed_rows(&self.layout, &effect);
        if let Some(layout) = effect.layout {
            self.set_dirty(layout.dirty, cx);
            self.layout = layout;
            self.sync_canvas_layout(cx);
            self.clamp_top();
        }
        self.apply_canvas_effect(effect.changed, effect.canvas, cx);
        let refetch = self.cache.invalidate(changed);
        self.refetch_rows(refetch, cx);
        if let Some(selection) = effect.selection {
            self.selection = selection;
        }
        if self.text.is_some() {
            super::geometry::clamp_selection(
                &mut self.selection,
                self.layout.rows,
                self.layout.columns.len(),
            );
        }
        if effect.selection.is_some() {
            self.reveal_cursor();
        }
        if let Some(status) = effect.status {
            self.layout.status = Some(status);
        }
        if let Some(dirty) = effect.dirty {
            self.set_dirty(dirty, cx);
        }
        if let Some(text) = effect.clipboard {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
        if let (Some(message), Some(prompt)) = (effect.prompt_message, self.prompt.as_mut()) {
            prompt.message = (!message.is_empty()).then(|| message.into());
        }
        if let Some(message) = effect.message {
            cx.emit(CustomEditorEvent::Message(message));
        }
        cx.notify();
    }

    /// Writes the document. An in-place save first checks that no other program changed the
    /// file since it was opened or last saved.
    pub(crate) fn save(
        &mut self,
        target: SaveTarget,
        close_after: bool,
        cx: &mut Context<'_, Self>,
    ) {
        if self.document.is_none() || !self.queue.push(Operation::Save(target, close_after)) {
            cx.emit(CustomEditorEvent::SaveFailed(
                tr!("extensions.custom_editor.the_editor_is_unavailable_or_busy").into(),
            ));
            return;
        }
        self.next_input(cx);
    }

    fn write(
        &self,
        document: Arc<OpenDocument>,
        target: SaveTarget,
        close_after: bool,
        cx: &Context<'_, Self>,
    ) {
        // The path always goes along, so an extension that missed a Save As still writes here.
        let (path, expected) = match target {
            SaveTarget::InPlace => (
                self.path.clone(),
                self.stamp.filter(|_| !self.layout.own_save_conflicts),
            ),
            SaveTarget::SaveAs(path) => (path, None),
        };
        let save_as = Some(path.to_string_lossy().into_owned());
        cx.spawn(async move |this, cx| {
            let written_path = path.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    if expected.is_some() && stamp_of(&path) != expected {
                        return Err(String::from(tr!(
                            "extensions.custom_editor.the_file_changed_on_disk_since"
                        )));
                    }
                    let effect = document
                        .save(save_as.as_deref())
                        .map_err(|error| error.to_string())?;
                    Ok((effect, stamp_of(&path)))
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                if view.document.is_none() {
                    return;
                }
                view.queue.finish();
                match result {
                    Ok((effect, stamp)) => {
                        view.stamp = stamp;
                        view.path.clone_from(&written_path);
                        view.known_path.clone_from(&written_path);
                        view.apply_effect(effect, cx);
                        view.set_dirty(false, cx);
                        cx.emit(CustomEditorEvent::Saved {
                            path: written_path,
                            stamp,
                            close_after: close_after && !view.queue.has_input(),
                        });
                    }
                    Err(message) => {
                        view.queue.cancel_saves();
                        cx.emit(CustomEditorEvent::SaveFailed(message));
                    }
                }
                view.next_input(cx);
            });
        })
        .detach();
    }

    /// The file changed on disk: a clean tab reads it again; a tab with edits keeps them.
    pub(crate) fn reload_from_disk(&mut self, cx: &mut Context<'_, Self>) {
        if self.document.is_some() && self.queue.push(Operation::Reload) {
            self.next_input(cx);
        }
    }

    fn reload(&self, document: Arc<OpenDocument>, cx: &Context<'_, Self>) {
        let path = self.path.clone();
        let renamed =
            (self.known_path != path).then(|| (Arc::clone(&self.editors), self.editor.clone()));
        cx.spawn(async move |this, cx| {
            let reloaded = cx
                .background_executor()
                .spawn(async move {
                    let (reopened, layout) = read_again(&document, renamed, &path)?;
                    Ok::<_, ExtensionError>((reopened, layout, stamp_of(&path), path))
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                if view.document.is_none() {
                    return;
                }
                view.queue.finish();
                match reloaded {
                    Ok((reopened, layout, stamp, path)) => {
                        if let Some(document) = reopened {
                            // The previous document's process end no longer stops this tab.
                            view.opening = view.opening.wrapping_add(1);
                            view.watch_end(&document, cx);
                            view.recovery = document.recovery();
                            view.document = Some(Arc::new(document));
                            view.known_path = path;
                        }
                        view.stamp = stamp;
                        view.apply_layout(layout, cx);
                    }
                    Err(error) => cx.emit(CustomEditorEvent::Message(error.to_string())),
                }
                view.next_input(cx);
                cx.notify();
            });
        })
        .detach();
    }
}
