//! Workbook tabs: Excel files (`.xlsx`, `.xlsm`, read-only `.xls`) in the Creso Tables grid.
//!
//! Each open workbook is its own entity ([`WorkbookView`]) over a [`Session`] from
//! `creso_workbook`. Nothing is read until the tab is first drawn; then the file opens on the
//! background executor, and each sheet is parsed there the first time it is shown. Only the
//! visible cells are drawn. Other tabs never touch any of this.

mod chrome;
mod commands;
mod editing;
mod grid;
mod tabs;
mod workspace;

use std::path::PathBuf;
use std::time::SystemTime;

use creso_core::DocumentId;
use creso_workbook::{SaveTarget, Session, Sheet, Workbook, WorkbookError};
use gpui_kit::{App, Context, EventEmitter, FocusHandle, Focusable, SharedString, Task};

use super::selection::{Selection, ShownRows};

pub(crate) use tabs::WorkbookTabs;
pub(crate) use workspace::{
    attach_view, open_workbook_file, reload_from_disk, render_document, save, save_as_target,
    undo_in_grid,
};

/// What a workbook tab tells the workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum WorkbookViewEvent {
    /// The unsaved-changes state changed.
    DirtyChanged(bool),
    /// A save finished; `stamp` is the written file's size and modification time.
    Saved {
        path: PathBuf,
        stamp: Option<(u64, SystemTime)>,
        close_after: bool,
    },
    /// A save failed; the edits are kept.
    SaveFailed(String),
    /// The user wants to save a copy (after a conflict).
    RequestSaveAs,
}

/// Lifecycle of the file in the tab.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Phase {
    /// Not opened yet (opens when first drawn).
    Idle,
    Opening,
    Ready,
    Failed(String),
}

/// Grid state of one sheet: what is shown and where the view is.
#[derive(Default)]
struct SheetGrid {
    selection: Selection,
    rows: ShownRows,
    top: usize,
    scroll_remainder: f32,
    scroll_x: f32,
    /// Characters each column is sized for.
    widths: Vec<usize>,
    /// Empty rows added below the used rows with Add Row.
    extra_rows: usize,
    /// The filter text the shown rows follow (empty: every row).
    filter: String,
    filter_task: Option<Task<()>>,
}

/// A workbook tab.
pub(crate) struct WorkbookView {
    doc_id: DocumentId,
    path: PathBuf,
    focus: FocusHandle,
    phase: Phase,
    session: Option<Session>,
    open_task: Option<Task<()>>,
    /// The sheet shown.
    active: usize,
    /// Grid state per sheet (`None` until the sheet loaded).
    grids: Vec<Option<SheetGrid>>,
    /// Sheets being read, and sheets that failed to load (with the reason).
    loading: Vec<(usize, Task<()>)>,
    failed: Vec<(usize, String)>,
    /// Window position and size of the grid from the last layout.
    viewport: [f32; 4],
    char_width: Option<(SharedString, f32)>,
    editing: Option<editing::CellEditor>,
    filter_bar: Option<chrome::FilterBar>,
    notice: Option<SharedString>,
    /// The last save failed because the file changed on disk.
    conflict: bool,
    dragging: bool,
    saving: Option<Task<()>>,
    /// The unsaved state last reported to the workspace.
    reported_dirty: bool,
    /// A sort or row insert waiting for the check of other sheets' formulas.
    row_move: Option<Task<()>>,
}

impl EventEmitter<WorkbookViewEvent> for WorkbookView {}

impl Focusable for WorkbookView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl WorkbookView {
    pub(crate) fn new(doc_id: DocumentId, path: PathBuf, cx: &Context<'_, Self>) -> Self {
        Self {
            doc_id,
            path,
            focus: cx.focus_handle(),
            phase: Phase::Idle,
            session: None,
            open_task: None,
            active: 0,
            grids: Vec::new(),
            loading: Vec::new(),
            failed: Vec::new(),
            viewport: [0.0; 4],
            char_width: None,
            editing: None,
            filter_bar: None,
            notice: None,
            conflict: false,
            dragging: false,
            saving: None,
            reported_dirty: false,
            row_move: None,
        }
    }

    /// Opens the file the first time the tab is drawn.
    fn open_if_needed(&mut self, cx: &Context<'_, Self>) {
        if self.phase != Phase::Idle {
            return;
        }
        self.phase = Phase::Opening;
        let path = self.path.clone();
        self.open_task = Some(cx.spawn(async move |this, cx| {
            let opened = cx
                .background_executor()
                .spawn(async move { Workbook::open(&path) })
                .await;
            let _ = this.update(cx, |view, cx| view.finish_open(opened, cx));
        }));
    }

    fn finish_open(&mut self, opened: Result<Workbook, WorkbookError>, cx: &mut Context<'_, Self>) {
        self.open_task = None;
        match opened {
            Ok(workbook) => {
                let session = Session::new(workbook);
                let count = session.book().sheets().len();
                self.active = first_visible(&session).min(count.saturating_sub(1));
                self.grids = (0..count).map(|_| None).collect();
                self.loading.clear();
                self.failed.clear();
                self.session = Some(session);
                self.phase = Phase::Ready;
                self.load_sheet(self.active, cx);
            }
            Err(error) => self.phase = Phase::Failed(error.to_string()),
        }
        cx.notify();
    }

    /// Reads sheet `index` on the background executor unless it is loaded or loading.
    fn load_sheet(&mut self, index: usize, cx: &Context<'_, Self>) {
        let Some(session) = &self.session else {
            return;
        };
        if session.sheet(index).is_some()
            || self.loading.iter().any(|(loading, _)| *loading == index)
            || self.failed.iter().any(|(failed, _)| *failed == index)
        {
            return;
        }
        let book = session.book().clone();
        let task = cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_executor()
                .spawn(async move { book.load_sheet(index) })
                .await;
            let _ = this.update(cx, |view, cx| view.finish_load(index, loaded, cx));
        });
        self.loading.push((index, task));
    }

    fn finish_load(
        &mut self,
        index: usize,
        loaded: Result<Sheet, WorkbookError>,
        cx: &mut Context<'_, Self>,
    ) {
        self.loading.retain(|(loading, _)| *loading != index);
        match loaded {
            Ok(sheet) => {
                if let Some(session) = self.session.as_mut() {
                    session.insert_sheet(index, sheet);
                }
                let widths = self.sample_widths(index);
                if let Some(slot) = self.grids.get_mut(index) {
                    *slot = Some(SheetGrid {
                        widths,
                        ..SheetGrid::default()
                    });
                }
                self.after_sheet_change(index);
            }
            Err(error) => self.failed.push((index, error.to_string())),
        }
        cx.notify();
    }

    /// Shows sheet `index` (loading it if needed).
    fn show_sheet(
        &mut self,
        index: usize,
        window: &mut gpui_kit::Window,
        cx: &mut Context<'_, Self>,
    ) {
        if index == self.active {
            return;
        }
        self.commit_edit(None, false, window, cx);
        self.clear_filter(cx);
        self.active = index;
        self.notice = None;
        self.conflict = false;
        self.load_sheet(index, cx);
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn sheet(&self) -> Option<&Sheet> {
        self.session.as_ref()?.sheet(self.active)
    }

    fn grid(&self) -> Option<&SheetGrid> {
        self.grids.get(self.active)?.as_ref()
    }

    fn grid_mut(&mut self) -> Option<&mut SheetGrid> {
        self.grids.get_mut(self.active)?.as_mut()
    }

    /// Rows the grid shows for sheet `index`: the used rows, one empty row to type into, and
    /// the rows added with Add Row.
    fn row_total(&self, index: usize) -> usize {
        let used = self
            .session
            .as_ref()
            .and_then(|session| session.sheet(index))
            .map_or(0, |sheet| sheet.row_count() as usize);
        let extra = self
            .grids
            .get(index)
            .and_then(Option::as_ref)
            .map_or(0, |grid| grid.extra_rows);
        used + 1 + extra
    }

    /// Columns the grid shows: the used ones and one more, at least eight.
    fn column_total(&self) -> usize {
        self.sheet()
            .map_or(0, |sheet| sheet.column_count() as usize + 1)
            .max(8)
    }

    /// Brings the shown rows and the selection in line with sheet `index` after it changed.
    fn after_sheet_change(&mut self, index: usize) {
        let total = self.row_total(index);
        let columns = self.column_total();
        let Some(grid) = self.grids.get_mut(index).and_then(Option::as_mut) else {
            return;
        };
        if !grid.rows.is_filtered() {
            grid.rows = ShownRows::All {
                first: 0,
                count: total,
            };
        }
        grid.selection.clamp(grid.rows.len().max(1), columns);
        grid.top = grid.top.min(grid.rows.len().saturating_sub(1));
    }

    /// Tells the workspace when the unsaved state changed.
    fn sync_dirty(&mut self, cx: &mut Context<'_, Self>) {
        let dirty = self.session.as_ref().is_some_and(Session::is_dirty);
        if dirty != self.reported_dirty {
            self.reported_dirty = dirty;
            cx.emit(WorkbookViewEvent::DirtyChanged(dirty));
        }
    }

    fn set_notice(&mut self, notice: impl Into<SharedString>, cx: &mut Context<'_, Self>) {
        self.notice = Some(notice.into());
        cx.notify();
    }

    /// Saves in place or to a new file on the background executor.
    pub(crate) fn save(
        &mut self,
        target: SaveTarget,
        close_after: bool,
        cx: &mut Context<'_, Self>,
    ) {
        self.finish_edit(cx);
        if self.saving.is_some() {
            cx.emit(WorkbookViewEvent::SaveFailed(
                "The workbook is still being saved.".into(),
            ));
            return;
        }
        let job = match self.session.as_ref().map(Session::save_job) {
            Some(Ok(job)) => job,
            Some(Err(refused)) => {
                cx.emit(WorkbookViewEvent::SaveFailed(refused.0));
                return;
            }
            None => return,
        };
        self.saving = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { job.run(&target) })
                .await;
            let _ = this.update(cx, |view, cx| view.finish_save(result, close_after, cx));
        }));
        cx.notify();
    }

    fn finish_save(
        &mut self,
        result: Result<creso_workbook::Saved, WorkbookError>,
        close_after: bool,
        cx: &mut Context<'_, Self>,
    ) {
        self.saving = None;
        match result {
            Ok(saved) => {
                self.conflict = false;
                if let Some(session) = self.session.as_mut() {
                    session.finish_save(&saved);
                }
                self.path.clone_from(&saved.path);
                self.notice = None;
                // Edits made while the save ran are not in the file: the tab stays unsaved
                // (and open) for them.
                let still_dirty = self.session.as_ref().is_some_and(Session::is_dirty);
                cx.emit(WorkbookViewEvent::Saved {
                    path: saved.path,
                    stamp: saved.stamp,
                    close_after: close_after && !still_dirty,
                });
                self.reported_dirty = false;
                self.sync_dirty(cx);
            }
            Err(WorkbookError::Conflict) => {
                self.conflict = true;
                self.set_notice(
                    "The file changed on disk since it was opened. Replace it with your version, or save a copy.",
                    cx,
                );
                if close_after {
                    cx.emit(WorkbookViewEvent::SaveFailed(
                        "The file changed on disk since it was opened.".into(),
                    ));
                }
            }
            Err(error) => cx.emit(WorkbookViewEvent::SaveFailed(error.to_string())),
        }
        cx.notify();
    }

    /// The file changed on disk: a tab without edits reads it again; a tab with edits keeps
    /// them and says so.
    pub(crate) fn reload_from_disk(&mut self, cx: &mut Context<'_, Self>) {
        if self.saving.is_some() {
            return;
        }
        if self.session.as_ref().is_some_and(Session::is_dirty) {
            self.set_notice(
                "The file changed on disk. Your edits are kept; saving asks before replacing it.",
                cx,
            );
            return;
        }
        if self.phase == Phase::Idle {
            return;
        }
        self.editing = None;
        self.filter_bar = None;
        self.notice = None;
        self.conflict = false;
        self.row_move = None;
        self.session = None;
        self.grids.clear();
        self.loading.clear();
        self.failed.clear();
        self.phase = Phase::Idle;
        self.open_if_needed(cx);
        cx.notify();
    }
}

/// The first sheet Excel does not hide.
fn first_visible(session: &Session) -> usize {
    session
        .book()
        .sheets()
        .iter()
        .position(|sheet| !sheet.hidden)
        .unwrap_or(0)
}
