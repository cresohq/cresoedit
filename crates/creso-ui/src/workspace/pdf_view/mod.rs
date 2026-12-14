//! PDF tabs: each open PDF is its own GPUI entity ([`PdfView`]) that talks to the installed
//! paged-document extension through a [`PdfBackend`] (normally a `PagedSession`).
//!
//! Nothing starts until the tab is first drawn: no process, no snapshot. Requests go out one at
//! a time from a [`JobQueue`] on the background executor; bitmaps live in one
//! [`BitmapCache`] shared by every tab.

mod backend;
mod cache;
mod edits;
mod find;
mod input;
mod jobs;
mod layout;
mod pages;
mod panel;
mod render;
mod runner;
mod search;
mod selection;
mod tabs;
mod text;
mod toolbar;

use std::collections::BTreeSet;
use std::path::PathBuf;

use creso_core::DocumentId;
use creso_extensions::ExtensionError;
use creso_extensions::paged_api::{PageSize, PagedDocumentTool, RenderGeneration, SaveTarget};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{App, AppContext as _, Context, EventEmitter, FocusHandle, Focusable, Window};

#[cfg(test)]
pub(crate) use backend::FakeBackend;
pub(crate) use backend::PdfBackend;
pub(crate) use cache::BitmapCache;
use edits::{EditModel, HighlightColor};
use jobs::{JobQueue, SaveJob};
use search::SearchCursor;
use selection::Selection;
pub(crate) use tabs::PdfTabs;
// Canvas editor tabs free their tile images the same way.
pub(crate) use tabs::{drop_images, drop_retired, has_retired, retire_images};

gpui_kit::actions!(
    pdf_view,
    [
        #[derive(Eq)]
        PdfCopy,
        #[derive(Eq)]
        PdfSelectAll,
        #[derive(Eq)]
        PdfFind,
        #[derive(Eq)]
        PdfUndo,
        #[derive(Eq)]
        PdfRedo,
        #[derive(Eq)]
        PdfPageUp,
        #[derive(Eq)]
        PdfPageDown,
        #[derive(Eq)]
        PdfFirstPage,
        #[derive(Eq)]
        PdfLastPage,
        #[derive(Eq)]
        PdfDelete,
        #[derive(Eq)]
        PdfHighlight,
        #[derive(Eq)]
        PdfEscape,
    ]
);

/// Session ids are unique across all tabs: they key the shared bitmap cache.
fn next_session_id() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// Key context of a focused PDF tab.
pub(crate) const PDF_CONTEXT: &str = "PdfView";

/// What a PDF tab tells the workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PdfViewEvent {
    /// The unsaved-changes state changed.
    DirtyChanged(bool),
    /// A save finished; the tab reopens from `path`. `stamp` is the written file's size and
    /// modification time (to ignore the file watcher's echo).
    Saved {
        path: PathBuf,
        stamp: Option<(u64, std::time::SystemTime)>,
        close_after: bool,
    },
    /// A save failed; the edits are kept.
    SaveFailed(String),
    /// The user wants to install the PDF extension.
    OpenExtensions,
    /// The user wants to save a copy (after a conflict).
    RequestSaveAs,
}

/// Whether a PDF extension is installed.
#[derive(Debug, Clone)]
enum Extension {
    /// The extension inventory has not loaded yet.
    Unknown,
    Missing,
    Ready(PagedDocumentTool),
}

/// Lifecycle of the document in the extension.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Phase {
    /// Not opened yet (opens when first drawn).
    Idle,
    Opening,
    Open,
    /// Saved; reopening from the written file.
    Reopening,
    Failed(String),
}

/// The Pages panel and the toolbar position.
#[derive(Debug, Clone)]
struct Chrome {
    panel_open: bool,
    /// Rows the Pages panel shows (thumbnails render only for these).
    panel_range: std::ops::Range<usize>,
    toolbar_at_bottom: bool,
}

/// One PDF tab.
pub(crate) struct PdfView {
    doc_id: DocumentId,
    path: PathBuf,
    focus: FocusHandle,
    cache: BitmapCache,
    extension: Extension,
    phase: Phase,
    /// The open document; `None` while a job runs with it or before it opens.
    backend: Option<Box<dyn PdfBackend>>,
    generation: RenderGeneration,
    render_generation: u64,
    /// The render being sent right now (not queued again meanwhile).
    in_flight: Option<cache::BitmapKey>,
    busy: bool,
    /// Render failures in a row; the first one retries at once (the process restarts).
    render_errors: u32,
    /// A save is queued or running; edits wait.
    saving: bool,
    /// Increments for every opened session; part of the bitmap cache key.
    session: u64,
    /// Source page sizes from the extension.
    pages: Vec<PageSize>,
    edits: EditModel,
    /// Bumped on every edit (layout cache key).
    edit_revision: u64,
    queue: JobQueue,
    view: render::ViewState,
    text: text::TextLayer,
    selection: Option<Selection>,
    dragging: bool,
    selected_pages: BTreeSet<usize>,
    selected_highlight: Option<u64>,
    highlight_color: HighlightColor,
    search: SearchCursor,
    find: Option<find::PdfFind>,
    /// "Go to page" field in the toolbar.
    page_input: gpui_kit::Entity<InputState>,
    _page_input_events: gpui_kit::Subscription,
    chrome: Chrome,
    /// Message shown above the pages (save errors, extension errors).
    banner: Option<render::Banner>,
}

impl EventEmitter<PdfViewEvent> for PdfView {}

impl Focusable for PdfView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl PdfView {
    pub(crate) fn new(
        doc_id: DocumentId,
        path: PathBuf,
        cache: BitmapCache,
        toolbar_at_bottom: bool,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        let page_input = cx.new(|cx| InputState::new(window, cx).placeholder("Page"));
        let page_input_events = cx.subscribe_in(
            &page_input,
            window,
            |this, input, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    let page = input.read(cx).value().trim().parse::<usize>().ok();
                    input.update(cx, |input, cx| input.set_value("", window, cx));
                    if let Some(page) = page.filter(|page| *page > 0) {
                        let last = this.edits.pages().len().saturating_sub(1);
                        this.go_to_page((page - 1).min(last), cx);
                    }
                    this.focus(window, cx);
                }
            },
        );
        Self {
            doc_id,
            path,
            focus: cx.focus_handle(),
            cache,
            extension: Extension::Unknown,
            phase: Phase::Idle,
            backend: None,
            generation: RenderGeneration::default(),
            render_generation: 0,
            in_flight: None,
            busy: false,
            render_errors: 0,
            saving: false,
            session: 0,
            pages: Vec::new(),
            edits: EditModel::default(),
            edit_revision: 0,
            queue: JobQueue::default(),
            view: render::ViewState::default(),
            text: text::TextLayer::default(),
            selection: None,
            dragging: false,
            selected_pages: BTreeSet::new(),
            selected_highlight: None,
            highlight_color: HighlightColor::default(),
            search: SearchCursor::default(),
            find: None,
            page_input,
            _page_input_events: page_input_events,
            chrome: Chrome {
                panel_open: false,
                panel_range: 0..0,
                toolbar_at_bottom,
            },
            banner: None,
        }
    }

    /// Sets the installed extension (`None` when none claims PDF). Starts nothing by itself.
    pub(crate) fn set_tool(&mut self, tool: Option<PagedDocumentTool>, cx: &mut Context<'_, Self>) {
        if let Some(tool) = tool {
            let changed = !matches!(self.extension, Extension::Ready(_));
            self.extension = Extension::Ready(tool);
            if changed && matches!(self.phase, Phase::Failed(_)) {
                self.phase = Phase::Idle;
            }
        } else {
            self.extension = Extension::Missing;
            self.shutdown_backend(cx);
            self.phase = Phase::Idle;
        }
        cx.notify();
    }

    /// Uses `backend` as the open document (the perf harness opens a fake one).
    #[cfg(test)]
    pub(crate) fn attach_backend(
        &mut self,
        backend: Box<dyn PdfBackend>,
        cx: &mut Context<'_, Self>,
    ) {
        self.extension = Extension::Missing;
        self.adopt_backend(backend, cx);
    }

    pub(crate) fn set_toolbar_at_bottom(&mut self, at_bottom: bool, cx: &mut Context<'_, Self>) {
        if self.chrome.toolbar_at_bottom != at_bottom {
            self.chrome.toolbar_at_bottom = at_bottom;
            cx.notify();
        }
    }

    /// Starts the extension and opens the file in the background.
    fn start_open(&mut self, cx: &Context<'_, Self>) {
        let Extension::Ready(tool) = &self.extension else {
            return;
        };
        if !matches!(self.phase, Phase::Idle) {
            return;
        }
        self.phase = Phase::Opening;
        let tool = tool.clone();
        let path = self.path.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { tool.open(&path) })
                .await;
            let _ = this.update(cx, |view, cx| match result {
                Ok(session) => view.adopt_backend(Box::new(session), cx),
                Err(error) => {
                    view.phase = Phase::Failed(error.to_string());
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Takes over a freshly opened document and resets everything tied to the previous one.
    fn adopt_backend(&mut self, backend: Box<dyn PdfBackend>, cx: &mut Context<'_, Self>) {
        let dropped = self.cache.remove_session(self.session);
        tabs::drop_images(dropped, cx);
        self.session = next_session_id();
        self.pages = backend.pages().to_vec();
        self.generation = backend.generation();
        self.backend = Some(backend);
        self.edits = EditModel::new(self.pages.len());
        self.edit_revision += 1;
        self.queue.clear();
        self.text.pages.clear();
        self.selection = None;
        self.selected_pages.clear();
        self.selected_highlight = None;
        self.text.select_all_pending = false;
        self.text.copy_pending = false;
        self.phase = Phase::Open;
        self.render_errors = 0;
        self.clamp_scroll();
        self.restart_search();
        self.emit_dirty(cx);
        self.request_visible(cx);
        cx.notify();
    }

    /// Ends the process in the background (extension removed or file reloaded).
    fn shutdown_backend(&mut self, cx: &App) {
        self.queue.clear();
        if self.queue.take_save().is_some() {
            self.saving = false;
            self.banner = None;
        }
        if let Some(backend) = self.backend.take() {
            cx.background_executor()
                .spawn(async move { backend.close() })
                .detach();
        }
    }

    /// Reopens the file after another program changed it, unless there are unsaved edits.
    /// While a request runs (or the document is opening), the reload waits for it.
    pub(crate) fn reload_from_disk(&mut self, cx: &mut Context<'_, Self>) {
        if self.edits.is_dirty() || matches!(self.phase, Phase::Idle) {
            return;
        }
        if self.busy || matches!(self.phase, Phase::Opening | Phase::Reopening) {
            self.queue.request_reload();
            return;
        }
        self.queue.take_reload();
        self.shutdown_backend(cx);
        self.phase = Phase::Idle;
        cx.notify();
    }

    /// Saves the edits. `SaveAs` writes a copy and the tab continues with it.
    pub(crate) fn save(
        &mut self,
        target: SaveTarget,
        close_after: bool,
        cx: &mut Context<'_, Self>,
    ) {
        if target == SaveTarget::InPlace && !self.edits.is_dirty() {
            // Nothing to write; a close request can go ahead.
            if close_after {
                cx.emit(PdfViewEvent::Saved {
                    path: self.path.clone(),
                    stamp: None,
                    close_after,
                });
            }
            return;
        }
        if self.saving {
            return;
        }
        if self.phase != Phase::Open {
            cx.emit(PdfViewEvent::SaveFailed(
                "The PDF is not open in the extension".into(),
            ));
            return;
        }
        let (pages, markup) = self.edits.save_request();
        self.queue.queue_save(SaveJob {
            pages,
            markup,
            target,
            close_after,
        });
        self.saving = true;
        self.banner = Some(render::Banner::saving());
        self.pump(cx);
        cx.notify();
    }

    fn finish_save(
        &mut self,
        close_after: bool,
        result: Result<jobs::Saved, ExtensionError>,
        cx: &mut Context<'_, Self>,
    ) {
        self.saving = false;
        match result {
            Ok(jobs::Saved { path, stamp }) => {
                self.banner = None;
                self.path.clone_from(&path);
                cx.emit(PdfViewEvent::Saved {
                    path: path.clone(),
                    stamp,
                    close_after,
                });
                if close_after {
                    return;
                }
                self.reopen(path, cx);
            }
            Err(error) => {
                let conflict = matches!(error, ExtensionError::Conflict);
                self.banner = Some(render::Banner::error(error.to_string(), conflict));
                cx.emit(PdfViewEvent::SaveFailed(error.to_string()));
            }
        }
        cx.notify();
    }

    /// Opens the saved file in a new session; the old one closes in the background.
    fn reopen(&mut self, path: PathBuf, cx: &Context<'_, Self>) {
        let Extension::Ready(tool) = self.extension.clone() else {
            return;
        };
        let old = self.backend.take();
        self.queue.clear();
        self.phase = Phase::Reopening;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    if let Some(old) = old {
                        old.close();
                    }
                    tool.open(&path)
                })
                .await;
            let _ = this.update(cx, |view, cx| match result {
                Ok(session) => view.adopt_backend(Box::new(session), cx),
                Err(error) => {
                    view.phase = Phase::Failed(error.to_string());
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn emit_dirty(&mut self, cx: &mut Context<'_, Self>) {
        if let Some(dirty) = self.edits.dirty_change() {
            cx.emit(PdfViewEvent::DirtyChanged(dirty));
        }
    }

    /// After any edit: layout, selection, and renders follow the new page list.
    fn after_edit(&mut self, cx: &mut Context<'_, Self>) {
        self.edit_revision += 1;
        self.selection = None;
        self.selected_pages
            .retain(|index| *index < self.edits.pages().len());
        self.emit_dirty(cx);
        self.request_visible(cx);
        cx.notify();
    }

    fn focus(&self, window: &mut Window, cx: &mut App) {
        self.focus.focus(window, cx);
    }
}
