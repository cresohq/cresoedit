//! Table view of CSV and TSV tabs, turned on by the Creso Tables extension.
//!
//! The tab's text editor stays the single source of truth: the grid ([`TableView`]) reads
//! the editor's rope through a [`Table`] of record and cell positions, and every grid edit is
//! applied to the editor as text, so undo, redo, the unsaved marker, encoding, and line
//! endings work exactly as in text mode. The grid follows the editor's edit events and parses
//! again only the records an edit touched; a full parse runs on the background executor, and
//! only while the grid is shown. Without the extension (or in text mode) nothing here runs.

mod commands;
mod editing;
mod find;
mod layout;
mod render;
mod rows;
mod selection;
mod tabs;
mod toolbar;
pub(crate) mod workbook;
mod workspace;

use std::sync::Arc;

use creso_core::table::{Delimiter, Table, TableError, detect_delimiter, detect_header};
use creso_core::{DocumentId, Rope};
use gpui_kit::component::input::{EditorState, InputEditsEvent};
use gpui_kit::{
    App, Context, Entity, EventEmitter, FocusHandle, Focusable, SharedString, Subscription, Task,
};

use selection::{Selection, ShownRows};

pub(crate) use tabs::TableTabs;
pub(crate) use workspace::{
    attach, grid_focus, render_document, render_text_mode_bar, set_text_mode,
    show_table_for_active, sync_extension, tab_holds_focus, tables_enabled, text_replaced,
    undo_in_grid,
};

gpui_kit::actions!(
    table_view,
    [
        #[derive(Eq)]
        TableLeft,
        #[derive(Eq)]
        TableRight,
        #[derive(Eq)]
        TableUp,
        #[derive(Eq)]
        TableDown,
        #[derive(Eq)]
        TableSelectLeft,
        #[derive(Eq)]
        TableSelectRight,
        #[derive(Eq)]
        TableSelectUp,
        #[derive(Eq)]
        TableSelectDown,
        #[derive(Eq)]
        TablePageUp,
        #[derive(Eq)]
        TablePageDown,
        #[derive(Eq)]
        TableSelectPageUp,
        #[derive(Eq)]
        TableSelectPageDown,
        #[derive(Eq)]
        TableRowStart,
        #[derive(Eq)]
        TableRowEnd,
        #[derive(Eq)]
        TableSelectRowStart,
        #[derive(Eq)]
        TableSelectRowEnd,
        #[derive(Eq)]
        TableStart,
        #[derive(Eq)]
        TableEnd,
        #[derive(Eq)]
        TableSelectStart,
        #[derive(Eq)]
        TableSelectEnd,
        #[derive(Eq)]
        TableSelectAll,
        #[derive(Eq)]
        TableEditCell,
        #[derive(Eq)]
        TableNextCell,
        #[derive(Eq)]
        TablePreviousCell,
        #[derive(Eq)]
        TableClearCells,
        #[derive(Eq)]
        TableCopy,
        #[derive(Eq)]
        TableCut,
        #[derive(Eq)]
        TablePaste,
        #[derive(Eq)]
        TableUndo,
        #[derive(Eq)]
        TableRedo,
        #[derive(Eq)]
        TableFind,
        #[derive(Eq)]
        TableEscape,
    ]
);

/// Key context of the grid while it has focus.
pub(crate) const TABLE_CONTEXT: &str = "TableView";

/// What the grid asks of the workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TableViewEvent {
    /// Show the tab's text editor instead of the grid.
    ShowText,
}

/// Whether the grid has a table to show.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Phase {
    /// Not parsed yet (parses when shown).
    Idle,
    /// The first parse is running.
    Parsing,
    Ready,
    Failed(String),
}

/// What a full parse produces.
struct Parsed {
    table: Table,
    header: bool,
    widths: Vec<usize>,
}

/// Whether the first row names the columns.
#[derive(Debug, Clone, Copy, Default)]
struct HeaderRow {
    /// The user's choice, or `None` to use the guess.
    choice: Option<bool>,
    /// Guessed by the first parse (and again after the delimiter changes), then kept, so
    /// edits do not turn a data row into column names.
    guess: Option<bool>,
}

/// The grid of one CSV or TSV tab.
pub(crate) struct TableView {
    doc_id: DocumentId,
    editor: Entity<EditorState>,
    focus: FocusHandle,
    /// The editor's current text.
    rope: Rope,
    /// Bumped with every text change; parse and filter results for an older text are dropped.
    generation: u64,
    phase: Phase,
    table: Arc<Table>,
    /// The text `table` describes (behind `rope` while a parse catches up).
    table_rope: Rope,
    /// `table` does not describe `rope`; a full parse is due.
    stale: bool,
    /// The running full parse and the text generation it parses.
    parse_task: Option<(u64, Task<()>)>,
    /// The grid is on screen (not text mode).
    shown: bool,
    /// The delimiter of the file name, used when guessing.
    path_delimiter: Option<Delimiter>,
    /// The user's delimiter, or `None` to guess.
    delimiter_choice: Option<Delimiter>,
    /// The delimiter in use: chosen, or guessed once and then kept.
    delimiter: Option<Delimiter>,
    header: HeaderRow,
    /// Characters each column is sized for.
    widths: Vec<usize>,
    rows: ShownRows,
    selection: Selection,
    /// First shown row on screen and the part of a row scrolled past it.
    top: usize,
    scroll_remainder: f32,
    scroll_x: f32,
    /// Window position and size of the grid from the last layout.
    viewport: [f32; 4],
    /// Measured monospace advance for the font family it was measured for.
    char_width: Option<(SharedString, f32)>,
    editing: Option<editing::CellEditor>,
    find: find::FindState,
    /// A short message under the toolbar (why an action did nothing).
    notice: Option<SharedString>,
    /// A mouse selection is being dragged.
    dragging: bool,
    /// Where the active cell moves once the table follows a committed cell edit.
    pending_motion: Option<selection::Motion>,
    /// The record count the find match was made for.
    rows_seen: usize,
    _edits: Subscription,
}

impl EventEmitter<TableViewEvent> for TableView {}

impl Focusable for TableView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl TableView {
    pub(crate) fn new(
        doc_id: DocumentId,
        editor: Entity<EditorState>,
        rope: Rope,
        path_delimiter: Option<Delimiter>,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        let edits = cx.subscribe(
            &editor,
            |this: &mut Self, _, event: &InputEditsEvent, cx| {
                this.follow_edits(event, cx);
            },
        );
        Self {
            doc_id,
            editor,
            focus: cx.focus_handle(),
            table_rope: rope.clone(),
            rope,
            generation: 0,
            phase: Phase::Idle,
            table: Arc::default(),
            stale: true,
            parse_task: None,
            shown: false,
            path_delimiter,
            delimiter_choice: None,
            delimiter: None,
            header: HeaderRow::default(),
            widths: Vec::new(),
            rows: ShownRows::default(),
            selection: Selection::default(),
            top: 0,
            scroll_remainder: 0.0,
            scroll_x: 0.0,
            viewport: [0.0; 4],
            char_width: None,
            editing: None,
            find: find::FindState::default(),
            notice: None,
            dragging: false,
            pending_motion: None,
            rows_seen: 0,
            _edits: edits,
        }
    }

    pub(crate) const fn editor(&self) -> &Entity<EditorState> {
        &self.editor
    }

    /// Whether the first row names the columns.
    fn header(&self) -> bool {
        self.header.choice.or(self.header.guess).unwrap_or(false)
    }

    /// The first record shown as a data row.
    fn first_row(&self) -> usize {
        usize::from(self.header()).min(self.table.row_count())
    }

    /// Columns the grid shows (at least one, so an empty file can get its first cell).
    fn column_count(&self) -> usize {
        self.table.column_count().max(1)
    }

    /// The grid was shown or hidden (text mode). Showing it parses the text if needed.
    pub(crate) fn set_shown(&mut self, shown: bool, cx: &mut Context<'_, Self>) {
        if self.shown == shown {
            return;
        }
        self.shown = shown;
        if shown {
            self.ensure_parsed(cx);
        } else {
            self.editing = None;
            self.parse_task = None;
            if self.phase == Phase::Parsing {
                self.phase = Phase::Idle;
            }
        }
        cx.notify();
    }

    /// The text was replaced without edit events (reload, replace in files).
    pub(crate) fn text_replaced(&mut self, rope: Rope, cx: &mut Context<'_, Self>) {
        self.generation = self.generation.wrapping_add(1);
        self.rope = rope;
        self.stale = true;
        self.ensure_parsed(cx);
    }

    /// Follows the editor's edits: patches the table while the grid is shown, otherwise only
    /// notes that a parse is due when it is shown again.
    fn follow_edits(&mut self, event: &InputEditsEvent, cx: &mut Context<'_, Self>) {
        let Some((_, rope)) = event.edits().last() else {
            return;
        };
        self.generation = self.generation.wrapping_add(1);
        self.rope = rope.clone();
        if !self.shown || self.stale || self.phase != Phase::Ready {
            self.stale = true;
            self.ensure_parsed(cx);
            return;
        }
        let table = Arc::make_mut(&mut self.table);
        // A refused patch leaves the table as it was, so it describes the text after the
        // last edit that patched until the full parse arrives.
        let mut patched = true;
        for (edit, rope) in event.edits() {
            if !table.patch(edit.start_byte, edit.old_end_byte, edit.new_end_byte, rope) {
                patched = false;
                break;
            }
            self.table_rope = rope.clone();
        }
        if patched {
            self.after_table_change(cx);
        } else {
            self.stale = true;
            self.after_table_change(cx);
            self.ensure_parsed(cx);
        }
        cx.notify();
    }

    /// Starts the first parse when the grid is drawn, and later ones when the table is out
    /// of date.
    fn parse_if_needed(&mut self, cx: &mut Context<'_, Self>) {
        if self.phase == Phase::Idle {
            self.phase = Phase::Parsing;
            self.start_parse(cx);
        } else {
            self.ensure_parsed(cx);
        }
    }

    /// Starts a full parse when the grid is shown, has been drawn, and the table is out of
    /// date (unless one for the current text is running).
    fn ensure_parsed(&mut self, cx: &mut Context<'_, Self>) {
        if !self.shown || self.phase == Phase::Idle || !self.stale {
            return;
        }
        if self
            .parse_task
            .as_ref()
            .is_some_and(|(generation, _)| *generation == self.generation)
        {
            return;
        }
        self.start_parse(cx);
    }

    fn start_parse(&mut self, cx: &mut Context<'_, Self>) {
        let rope = self.rope.clone();
        let generation = self.generation;
        let delimiter = self.delimiter_choice.or(self.delimiter);
        let hint = self.path_delimiter;
        let task = cx.spawn(async move |this, cx| {
            let parsed_rope = rope.clone();
            let result = cx
                .background_executor()
                .spawn(async move { parse(&rope, delimiter, hint) })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.finish_parse(generation, parsed_rope, result, cx);
            });
        });
        self.parse_task = Some((generation, task));
        cx.notify();
    }

    fn finish_parse(
        &mut self,
        generation: u64,
        rope: Rope,
        result: Result<Parsed, TableError>,
        cx: &mut Context<'_, Self>,
    ) {
        self.parse_task = None;
        if generation != self.generation {
            // The text changed while parsing: parse the new text.
            if self.phase == Phase::Parsing {
                self.start_parse(cx);
            } else {
                self.ensure_parsed(cx);
            }
            return;
        }
        match result {
            Ok(parsed) => {
                self.delimiter = Some(parsed.table.delimiter());
                self.header.guess.get_or_insert(parsed.header);
                self.widths = parsed.widths;
                self.table = Arc::new(parsed.table);
                self.table_rope = rope;
                self.stale = false;
                self.phase = Phase::Ready;
                self.after_table_change(cx);
            }
            Err(error) => {
                // Not again for the same text: an edit or another delimiter retries.
                self.stale = false;
                self.phase = Phase::Failed(error.to_string());
            }
        }
        cx.notify();
    }

    /// Brings the shown rows, the selection, and the column sizes in line with the table.
    fn after_table_change(&mut self, cx: &mut Context<'_, Self>) {
        if self.table.row_count() != self.rows_seen {
            self.rows_seen = self.table.row_count();
            self.find.forget_match();
        }
        let columns = self.table.column_count();
        if self.widths.len() < columns {
            self.widths.resize(columns, layout::MAX_SIZED_CHARS / 6);
        }
        if self.find.filter_query().is_empty() {
            let first = self.first_row();
            self.rows = ShownRows::All {
                first,
                count: self.table.row_count() - first,
            };
        } else {
            self.refresh_filter(cx);
        }
        let rows = self.rows.len().max(1);
        self.selection.clamp(rows, self.column_count());
        self.top = self.top.min(self.rows.len().saturating_sub(1));
        if let Some(motion) = self.pending_motion.take() {
            self.move_selection(motion, false, cx);
        }
    }

    /// Uses `choice` (or guesses again with `None`) and parses the text with it.
    fn set_delimiter(&mut self, choice: Option<Delimiter>, cx: &mut Context<'_, Self>) {
        if self.delimiter_choice == choice && choice.is_some() {
            return;
        }
        self.delimiter_choice = choice;
        self.delimiter = None;
        self.header.guess = None;
        self.editing = None;
        self.stale = true;
        self.generation = self.generation.wrapping_add(1);
        self.ensure_parsed(cx);
    }

    /// Shows the first row as column names, as data, or as guessed (`None`).
    fn set_header(&mut self, choice: Option<bool>, cx: &mut Context<'_, Self>) {
        self.header.choice = choice;
        self.editing = None;
        self.after_table_change(cx);
        cx.notify();
    }

    fn set_notice(&mut self, notice: impl Into<SharedString>, cx: &mut Context<'_, Self>) {
        self.notice = Some(notice.into());
        cx.notify();
    }
}

/// Parses `rope` with `delimiter` (guessing it when `None`), guesses the header, and sizes
/// the columns. Runs on the background executor.
fn parse(
    rope: &Rope,
    delimiter: Option<Delimiter>,
    hint: Option<Delimiter>,
) -> Result<Parsed, TableError> {
    let delimiter = delimiter.unwrap_or_else(|| detect_delimiter(rope, hint));
    let table = Table::parse(rope, delimiter)?;
    let header = detect_header(&table, rope);
    let widths = layout::sample_widths(&table, rope);
    Ok(Parsed {
        table,
        header,
        widths,
    })
}
