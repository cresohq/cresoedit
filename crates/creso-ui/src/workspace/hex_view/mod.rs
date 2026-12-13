//! Hex tabs: each open hex document is its own GPUI entity ([`HexView`]) over a
//! [`HexBuffer`] from `creso_core::hex`.
//!
//! Nothing is read until the tab is first drawn, and then only its metadata: the visible rows'
//! pages load on the background executor into a small per-tab cache. Search and save stream a
//! snapshot of the buffer off the UI thread. Text tabs never touch any of this.

mod edit;
mod find;
mod geometry;
mod marks;
mod pages;
mod render;
mod rows;
mod status;
mod tabs;
mod typing;
mod workspace;

use std::collections::HashSet;
use std::path::PathBuf;

use creso_core::DocumentId;
use creso_core::hex::{
    HexBuffer, HexCursor, HexError, HexSaveTarget, HexSaved, PageCache, PageKey,
};
use gpui_kit::{App, Context, EventEmitter, FocusHandle, Focusable, SharedString};

pub(in crate::workspace) use rows::measure_char_width;
pub(crate) use tabs::HexTabs;
pub(crate) use workspace::{
    attach_viewer_tab, dismiss_notice, editor_enabled, on_open_as_hex, open_active_file,
    open_binary_file, reload_from_disk, render_document, save, show_extension, sync_extension,
    tabs_allowed_for,
};

gpui_kit::actions!(
    hex_view,
    [
        #[derive(Eq)]
        HexLeft,
        #[derive(Eq)]
        HexRight,
        #[derive(Eq)]
        HexUp,
        #[derive(Eq)]
        HexDown,
        #[derive(Eq)]
        HexSelectLeft,
        #[derive(Eq)]
        HexSelectRight,
        #[derive(Eq)]
        HexSelectUp,
        #[derive(Eq)]
        HexSelectDown,
        #[derive(Eq)]
        HexPageUp,
        #[derive(Eq)]
        HexPageDown,
        #[derive(Eq)]
        HexSelectPageUp,
        #[derive(Eq)]
        HexSelectPageDown,
        #[derive(Eq)]
        HexRowStart,
        #[derive(Eq)]
        HexRowEnd,
        #[derive(Eq)]
        HexSelectRowStart,
        #[derive(Eq)]
        HexSelectRowEnd,
        #[derive(Eq)]
        HexStart,
        #[derive(Eq)]
        HexEnd,
        #[derive(Eq)]
        HexSelectStart,
        #[derive(Eq)]
        HexSelectEnd,
        #[derive(Eq)]
        HexSelectAll,
        #[derive(Eq)]
        HexSwitchPane,
        #[derive(Eq)]
        HexBackspace,
        #[derive(Eq)]
        HexDelete,
        #[derive(Eq)]
        HexUndo,
        #[derive(Eq)]
        HexRedo,
        #[derive(Eq)]
        HexFind,
        #[derive(Eq)]
        HexGoTo,
        #[derive(Eq)]
        HexToggleInsert,
        #[derive(Eq)]
        HexEscape,
    ]
);

/// Key context of a hex tab's byte area while it has focus.
pub(crate) const HEX_CONTEXT: &str = "HexView";

/// What a hex tab tells the workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum HexViewEvent {
    /// The unsaved-changes state changed.
    DirtyChanged(bool),
    /// A save finished. `stamp` is the written file's size and modification time (to ignore
    /// the file watcher's echo).
    Saved {
        path: PathBuf,
        stamp: Option<(u64, std::time::SystemTime)>,
        close_after: bool,
    },
    /// A save failed; the edits are kept.
    SaveFailed(String),
    /// The user wants to install or enable the Hex Editor extension.
    OpenExtensions,
    /// The user wants to save a copy (after a conflict).
    RequestSaveAs,
}

/// Whether the Hex Editor extension is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Extension {
    /// The extension inventory has not loaded yet.
    Unknown,
    Missing,
    Ready,
}

/// Lifecycle of the file in the tab.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Phase {
    /// Not opened yet (opens when first drawn).
    Idle,
    Opening,
    Open,
    Failed(String),
}

/// Whether a banner reports a failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tone {
    Info,
    Error,
}

/// What typing does to the bytes under the cursor.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum EditMode {
    #[default]
    Overwrite,
    Insert,
}

/// A message above the bytes, with the actions that fit it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Banner {
    message: SharedString,
    tone: Tone,
    /// Offer to replace the changed file anyway.
    offer_overwrite: bool,
    /// Offer Save As….
    offer_save_as: bool,
    /// Offer to read the file again, dropping the edits.
    offer_reload: bool,
}

impl Banner {
    fn info(message: impl Into<SharedString>) -> Self {
        Self {
            message: message.into(),
            tone: Tone::Info,
            offer_overwrite: false,
            offer_save_as: false,
            offer_reload: false,
        }
    }

    fn error(message: impl Into<SharedString>) -> Self {
        Self {
            tone: Tone::Error,
            ..Self::info(message)
        }
    }
}

/// One hex tab.
pub(crate) struct HexView {
    doc_id: DocumentId,
    path: PathBuf,
    focus: FocusHandle,
    extension: Extension,
    phase: Phase,
    buffer: Option<HexBuffer>,
    cache: PageCache,
    /// Pages being read in the background.
    loading: HashSet<PageKey>,
    /// A page could not be read; no more are requested until the file is read again.
    load_failed: bool,
    cursor: HexCursor,
    mode: EditMode,
    /// First row on screen and the part of a row scrolled past it.
    top_row: u64,
    scroll_remainder: f32,
    /// Window position and size of the byte area from the last layout.
    viewport: [f32; 4],
    /// Measured monospace advance for the font family it was measured for.
    char_width: Option<(SharedString, f32)>,
    /// Mouse selection or scrollbar drag in progress.
    drag: Option<render::Drag>,
    saving: bool,
    /// The unsaved state last reported to the workspace.
    reported_dirty: bool,
    banner: Option<Banner>,
    find: find::FindState,
}

impl EventEmitter<HexViewEvent> for HexView {}

impl Focusable for HexView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl HexView {
    pub(crate) fn new(
        doc_id: DocumentId,
        path: PathBuf,
        enabled: Option<bool>,
        cx: &Context<'_, Self>,
    ) -> Self {
        Self {
            doc_id,
            path,
            focus: cx.focus_handle(),
            extension: match enabled {
                None => Extension::Unknown,
                Some(false) => Extension::Missing,
                Some(true) => Extension::Ready,
            },
            phase: Phase::Idle,
            buffer: None,
            cache: PageCache::default(),
            loading: HashSet::new(),
            load_failed: false,
            cursor: HexCursor::default(),
            mode: EditMode::Overwrite,
            top_row: 0,
            scroll_remainder: 0.0,
            viewport: [0.0; 4],
            char_width: None,
            drag: None,
            saving: false,
            reported_dirty: false,
            banner: None,
            find: find::FindState::default(),
        }
    }

    /// The extension was turned on or off. A tab that already shows its bytes keeps working
    /// (so no edit is lost); one that has not opened waits for the extension.
    pub(crate) fn set_enabled(&mut self, enabled: bool, cx: &mut Context<'_, Self>) {
        let next = if enabled {
            Extension::Ready
        } else {
            Extension::Missing
        };
        if self.extension != next {
            self.extension = next;
            if enabled && matches!(self.phase, Phase::Failed(_)) {
                self.phase = Phase::Idle;
            }
            cx.notify();
        }
    }

    fn is_dirty(&self) -> bool {
        self.buffer.as_ref().is_some_and(HexBuffer::is_dirty)
    }

    /// Opens the file in the background (first draw, reload, or Try Again).
    fn start_open(&mut self, cx: &Context<'_, Self>) {
        if self.extension != Extension::Ready || self.phase != Phase::Idle {
            return;
        }
        self.phase = Phase::Opening;
        let path = self.path.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { HexBuffer::open(&path) })
                .await;
            let _ = this.update(cx, |view, cx| match result {
                Ok(buffer) => view.adopt(buffer, cx),
                Err(error) => {
                    view.phase = Phase::Failed(error.to_string());
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Shows a freshly opened buffer; the cursor and scroll position stay where they were.
    fn adopt(&mut self, buffer: HexBuffer, cx: &mut Context<'_, Self>) {
        let len = buffer.len();
        self.buffer = Some(buffer);
        self.cache.clear();
        self.loading.clear();
        self.load_failed = false;
        self.cursor.clamp(len);
        self.cursor.anchor = None;
        self.top_row = self
            .top_row
            .min(geometry::max_top_row(len, self.visible_rows()));
        self.phase = Phase::Open;
        self.find.forget_match();
        self.emit_dirty(cx);
        cx.notify();
    }

    /// Reads the file again after another program changed it. With unsaved edits the tab keeps
    /// them and says that the file changed; saving then asks before replacing it.
    pub(crate) fn reload_from_disk(&mut self, cx: &mut Context<'_, Self>) {
        if self.is_dirty() {
            self.note_external_change(cx);
            return;
        }
        if self.saving || self.phase != Phase::Open {
            return;
        }
        self.discard_and_reload(cx);
    }

    /// The file changed on disk while the tab has unsaved edits.
    pub(crate) fn note_external_change(&mut self, cx: &mut Context<'_, Self>) {
        if !self.is_dirty() || self.saving {
            return;
        }
        let mut banner = Banner::info(
            "The file changed on disk. Your edits are kept; saving will ask before replacing it.",
        );
        banner.offer_reload = true;
        banner.offer_save_as = true;
        self.banner = Some(banner);
        cx.notify();
    }

    /// Drops the buffer (and any edits) and opens the file again.
    fn discard_and_reload(&mut self, cx: &mut Context<'_, Self>) {
        if self.saving {
            return;
        }
        self.buffer = None;
        self.banner = None;
        self.phase = Phase::Idle;
        self.emit_dirty(cx);
        self.start_open(cx);
        cx.notify();
    }

    /// Saves the bytes. `SaveAs` writes a copy and the tab continues with it.
    pub(crate) fn save(
        &mut self,
        target: HexSaveTarget,
        close_after: bool,
        cx: &mut Context<'_, Self>,
    ) {
        let in_place = matches!(target, HexSaveTarget::InPlace { .. });
        if in_place && !self.is_dirty() {
            if close_after {
                cx.emit(HexViewEvent::Saved {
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
        let Some(buffer) = self.buffer.as_ref() else {
            cx.emit(HexViewEvent::SaveFailed("The file is not open yet".into()));
            return;
        };
        let snapshot = buffer.snapshot();
        let origin = buffer.source().clone();
        self.saving = true;
        self.banner = Some(Banner::info("Saving…"));
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { creso_core::hex::save(&snapshot, &origin, &target) })
                .await;
            let _ = this.update(cx, |view, cx| view.finish_save(result, close_after, cx));
        })
        .detach();
        cx.notify();
    }

    fn finish_save(
        &mut self,
        result: Result<HexSaved, HexError>,
        close_after: bool,
        cx: &mut Context<'_, Self>,
    ) {
        self.saving = false;
        match result {
            Ok(saved) => {
                self.banner = None;
                self.path.clone_from(&saved.path);
                let adopted = self
                    .buffer
                    .as_mut()
                    .is_some_and(|buffer| buffer.mark_saved(saved.source.clone()));
                if !adopted {
                    // Another program changed the file right after it was written.
                    self.adopt(HexBuffer::from_source(saved.source.clone()), cx);
                    self.banner = Some(Banner::info(
                        "The file changed right after saving; showing it as it is now.",
                    ));
                }
                self.emit_dirty(cx);
                cx.emit(HexViewEvent::Saved {
                    path: saved.path,
                    stamp: saved.stamp,
                    close_after,
                });
            }
            Err(error) => {
                let mut banner = Banner::error(error.to_string());
                match error {
                    HexError::Conflict => {
                        banner.offer_overwrite = true;
                        banner.offer_save_as = true;
                        banner.offer_reload = true;
                    }
                    HexError::SourceChanged => banner.offer_reload = true,
                    _ => banner.offer_save_as = true,
                }
                self.banner = Some(banner);
                cx.emit(HexViewEvent::SaveFailed(error.to_string()));
            }
        }
        cx.notify();
    }

    fn emit_dirty(&mut self, cx: &mut Context<'_, Self>) {
        let dirty = self.is_dirty();
        if dirty != self.reported_dirty {
            self.reported_dirty = dirty;
            cx.emit(HexViewEvent::DirtyChanged(dirty));
        }
    }

    fn visible_rows(&self) -> u64 {
        geometry::visible_rows(self.viewport[3])
    }
}
