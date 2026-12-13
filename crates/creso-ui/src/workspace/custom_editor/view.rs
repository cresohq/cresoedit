//! One custom editor tab: opens its file through the extension, fetches the visible rows in
//! pages on the background executor, and sends input one request at a time.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;

use creso_core::DocumentId;
use creso_extensions::editors::{Effect, ExtensionEditors, Input, Layout, OpenDocument, Selection};
use gpui_kit::{ClipboardItem, Context, EventEmitter, FocusHandle, Focusable, SharedString};

use super::model::{PAGE, RowCache};

/// [`PAGE`] as the request's row count.
const ROWS_PER_REQUEST: u32 = 64;
const _: () = assert!(ROWS_PER_REQUEST as u64 == PAGE);
/// Inputs waiting for the extension; more are dropped.
const MAX_QUEUED: usize = 256;

/// What a custom editor tab tells the workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CustomEditorEvent {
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

/// Where a save writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SaveTarget {
    /// The open file. Without `overwrite`, a file another program changed is not replaced.
    InPlace { overwrite: bool },
    /// A new path chosen in the save dialog.
    SaveAs(PathBuf),
}

pub(crate) struct CustomEditorView {
    pub(super) doc_id: DocumentId,
    pub(super) path: PathBuf,
    pub(super) focus: FocusHandle,
    pub(super) editors: Arc<ExtensionEditors>,
    pub(super) editor: String,
    pub(super) phase: Phase,
    document: Option<Arc<OpenDocument>>,
    pub(super) layout: Layout,
    pub(super) cache: RowCache,
    pub(super) selection: Selection,
    /// First visible row.
    pub(super) top: u64,
    /// Rows' area (x, y, width, height) from the last frame.
    pub(super) viewport: [f32; 4],
    pub(super) drag: Option<super::input::Drag>,
    pub(super) scroll_remainder: f32,
    pub(super) char_width: Option<(SharedString, f32)>,
    pub(super) dirty: bool,
    /// File size and modification time when it was opened or last saved.
    stamp: Option<(u64, std::time::SystemTime)>,
    inputs: VecDeque<Input>,
    input_running: bool,
}

impl EventEmitter<CustomEditorEvent> for CustomEditorView {}

impl Focusable for CustomEditorView {
    fn focus_handle(&self, _: &gpui_kit::App) -> FocusHandle {
        self.focus.clone()
    }
}

/// Size and modification time of `path`. Blocking.
#[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
fn stamp_of(path: &std::path::Path) -> Option<(u64, std::time::SystemTime)> {
    let metadata = std::fs::metadata(path).ok()?;
    Some((metadata.len(), metadata.modified().ok()?))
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
            path,
            focus: cx.focus_handle(),
            editors,
            editor,
            phase: Phase::Idle,
            document: None,
            layout: Layout::default(),
            cache: RowCache::default(),
            selection: Selection::default(),
            top: 0,
            viewport: [0.0; 4],
            drag: None,
            scroll_remainder: 0.0,
            char_width: None,
            dirty: false,
            stamp: None,
            inputs: VecDeque::new(),
            input_running: false,
        }
    }

    pub(crate) fn extension_id(&self) -> &str {
        self.editors.extension_id()
    }

    /// Opens the file through the extension (called on first draw).
    pub(super) fn start_open(&mut self, cx: &Context<'_, Self>) {
        self.phase = Phase::Opening;
        let editors = Arc::clone(&self.editors);
        let editor = self.editor.clone();
        let path = self.path.clone();
        cx.spawn(async move |this, cx| {
            let opened = cx
                .background_executor()
                .spawn(async move {
                    let stamp = stamp_of(&path);
                    editors
                        .open(&editor, &path.to_string_lossy())
                        .map(|(document, layout)| (document, layout, stamp))
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                if view.phase != Phase::Opening {
                    // Stopped while opening (the extension was turned off): drop the document.
                    return;
                }
                match opened {
                    Ok((document, layout, stamp)) => {
                        view.document = Some(Arc::new(document));
                        view.stamp = stamp;
                        view.apply_layout(layout, cx);
                        view.phase = Phase::Open;
                    }
                    Err(error) => {
                        view.phase = Phase::Failed(format!("Could not open: {error}").into());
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
        self.clamp_top();
    }

    fn set_dirty(&mut self, dirty: bool, cx: &mut Context<'_, Self>) {
        if self.dirty != dirty {
            self.dirty = dirty;
            cx.emit(CustomEditorEvent::DirtyChanged(dirty));
        }
    }

    /// The extension stopped (disabled, removed or crashed): the tab says so and keeps
    /// nothing open.
    pub(crate) fn stop(&mut self, reason: &str, cx: &mut Context<'_, Self>) {
        self.document = None;
        self.inputs.clear();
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
            cx.spawn(async move |this, cx| {
                let rows = cx
                    .background_executor()
                    .spawn(async move { document.rows(page * PAGE, ROWS_PER_REQUEST) })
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
    pub(super) fn send(&mut self, input: Input, cx: &Context<'_, Self>) {
        if self.document.is_none() || self.inputs.len() >= MAX_QUEUED {
            return;
        }
        self.inputs.push_back(input);
        self.next_input(cx);
    }

    /// Tells the extension where the cursor went. A move waiting in the queue already
    /// carries the newest selection, so moves do not pile up.
    pub(super) fn send_selection(&mut self, cx: &Context<'_, Self>) {
        if self.inputs.back() != Some(&Input::Select) {
            self.send(Input::Select, cx);
        }
    }

    fn next_input(&mut self, cx: &Context<'_, Self>) {
        if self.input_running {
            return;
        }
        let (Some(document), Some(input)) = (self.document.clone(), self.inputs.pop_front()) else {
            return;
        };
        self.input_running = true;
        let selection = self.selection;
        cx.spawn(async move |this, cx| {
            let effect = cx
                .background_executor()
                .spawn(async move { document.input(input, selection) })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.input_running = false;
                match effect {
                    Ok(mut effect) => {
                        if view.selection != selection {
                            // The user moved the cursor meanwhile; that move wins.
                            effect.selection = None;
                        }
                        view.apply_effect(effect, cx);
                    }
                    Err(error) => cx.emit(CustomEditorEvent::Message(error.to_string())),
                }
                view.next_input(cx);
            });
        })
        .detach();
    }

    pub(super) fn apply_effect(&mut self, effect: Effect, cx: &mut Context<'_, Self>) {
        if let Some(layout) = effect.layout {
            let selection = self.selection;
            self.apply_layout(layout, cx);
            self.selection = selection;
        }
        self.cache.invalidate(effect.changed);
        if let Some(selection) = effect.selection {
            self.selection = selection;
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
        if let Some(message) = effect.message {
            cx.emit(CustomEditorEvent::Message(message));
        }
        cx.notify();
    }

    /// Writes the document. An in-place save first checks that no other program changed the
    /// file since it was opened or last saved.
    pub(crate) fn save(&self, target: SaveTarget, close_after: bool, cx: &mut Context<'_, Self>) {
        let Some(document) = self.document.clone() else {
            cx.emit(CustomEditorEvent::SaveFailed(
                "The editor is not open".into(),
            ));
            return;
        };
        // The path always goes along, so an extension that missed a Save As still writes here.
        let (path, expected) = match target {
            SaveTarget::InPlace { overwrite } => {
                (self.path.clone(), self.stamp.filter(|_| !overwrite))
            }
            SaveTarget::SaveAs(path) => (path, None),
        };
        let save_as = Some(path.to_string_lossy().into_owned());
        cx.spawn(async move |this, cx| {
            let written_path = path.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    if expected.is_some() && stamp_of(&path) != expected {
                        return Err(String::from(
                            "The file changed on disk since it was opened. Use Save As to keep both versions.",
                        ));
                    }
                    let effect = document.save(save_as.as_deref()).map_err(|error| error.to_string())?;
                    Ok((effect, stamp_of(&path)))
                })
                .await;
            let _ = this.update(cx, |view, cx| match result {
                Ok((effect, stamp)) => {
                    view.stamp = stamp;
                    view.path.clone_from(&written_path);
                    view.apply_effect(effect, cx);
                    view.set_dirty(false, cx);
                    cx.emit(CustomEditorEvent::Saved {
                        path: written_path,
                        stamp,
                        close_after,
                    });
                }
                Err(message) => cx.emit(CustomEditorEvent::SaveFailed(message)),
            });
        })
        .detach();
    }

    /// The file changed on disk: a clean tab reads it again; a tab with edits keeps them.
    pub(crate) fn reload_from_disk(&mut self, cx: &mut Context<'_, Self>) {
        let Some(document) = self.document.clone().filter(|_| !self.dirty) else {
            return;
        };
        let path = self.path.clone();
        cx.spawn(async move |this, cx| {
            let reloaded = cx
                .background_executor()
                .spawn(async move { document.reload().map(|layout| (layout, stamp_of(&path))) })
                .await;
            let _ = this.update(cx, |view, cx| {
                match reloaded {
                    Ok((layout, stamp)) => {
                        view.stamp = stamp;
                        view.apply_layout(layout, cx);
                    }
                    Err(error) => cx.emit(CustomEditorEvent::Message(error.to_string())),
                }
                cx.notify();
            });
        })
        .detach();
    }
}
