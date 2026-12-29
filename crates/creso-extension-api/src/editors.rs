//! Custom editors: file tabs drawn by the host from rows a session extension returns
//! (`ui.editors` capability).
//!
//! A package declares its editors in `[[editors]]` of its manifest, with the file extensions
//! they open. When such a file opens, the host starts the package's session if it does not run
//! yet and opens each file as a [`crate::session::Handle`]:
//!
//! - [`method::OPEN`] with [`OpenParams`]: read the file and answer with a [`Layout`].
//! - [`method::ROWS`] with [`RowsParams`]: answer with [`Rows`]. The host asks only for the
//!   visible rows and a few around them, and never waits for the answer while drawing.
//! - [`method::INPUT`] with [`InputParams`]: a key, text, click, toolbar command, clipboard or
//!   undo request. Answer with an [`Effect`] that says what changed.
//! - [`method::SAVE`] with [`SaveParams`]: write the content. Answer with an [`Effect`].
//! - [`method::RELOAD`]: the file changed on disk and has no unsaved changes; read it again
//!   and answer with a [`Layout`].
//! - Closing the tab releases the handle ([`crate::session::Service::release`]).
//!
//! An editor with `surface = "canvas"` ([`Surface::Canvas`]) draws pictures instead of rows: its
//! [`Layout::canvas`] gives the document size, [`method::TILE`] with [`TileParams`] asks for
//! tiles, pointer input arrives as [`Input::Pointer`], and [`Effect::canvas`] names regions to
//! draw again and [`Overlay`] shapes the host draws above the tiles.
//!
//! By default the package owns the content, its undo history and the file. With
//! `text_buffer = true` the host owns all three. Return a provisional layout on open,
//! consume [`method::TEXT`] updates, and propose edits through [`Effect::transaction`].
//! The grid sees the same unsaved text as the text editor. The host draws the grid,
//! scrolls, shows the cursor and selection, and manages focus, theme, clipboard, dialogs and
//! the tab's unsaved marker. Every request carries the document's revision, so the host drops
//! rows that belong to an older one.

use std::time::Duration;

use serde::{Deserialize, Serialize};

pub mod transfer;
/// Full editable value, in UTF-8 bytes.
pub const MAX_CELL: usize = 1024 * 1024;

/// Capability name in the session handshake.
pub const CAPABILITY: &str = "ui.editors";
/// Most rows in one [`Rows`] answer.
pub const MAX_ROWS: usize = 512;
/// Most columns of a layout.
pub const MAX_COLUMNS: usize = 256;
/// Longest cell, header or status text in bytes.
pub const MAX_TEXT: usize = 1024;
/// Most toolbar items.
pub const MAX_TOOLS: usize = 32;
/// Longest [`Effect::clipboard`] text in bytes.
pub const MAX_CLIPBOARD: usize = 8 * 1024 * 1024;

/// Time the host allows for opening, reloading, restoring and saving a file, for text updates and
/// full cells, and for the inputs named at [`Input::deadline`].
pub const FILE_DEADLINE: Duration = Duration::from_secs(60);
/// Time the host allows for rows, tiles and every other input. An editor that needs longer should
/// answer early and finish later.
pub const QUICK_DEADLINE: Duration = Duration::from_secs(10);

/// Request methods of the capability.
pub mod method {
    /// Upload an oversized serialized cell submission, one transfer part at a time.
    pub const INPUT_PART: &str = "editor.input-part";
    /// Read the full editable string at a Cell.
    pub const CELL_TEXT: &str = "editor.cell-text";
    /// Continue a large input reply at a UTF-8 byte offset.
    pub const CHUNK: &str = "editor.chunk";
    /// Capture the current view before switching to text.
    pub const VIEW: &str = "editor.view";
    /// Restore a captured view after the initial text sync.
    pub const RESUME: &str = "editor.resume";
    /// Apply a batch of confirmed edits in memory: [`super::RestoreParams`] → [`super::Layout`].
    pub const RESTORE: &str = "editor.restore";
    /// Host text changes: [`super::TextUpdate`] → [`super::Effect`].
    pub const TEXT: &str = "editor.text";
    /// Open a file: [`super::OpenParams`] → [`super::Layout`].
    pub const OPEN: &str = "editor.open";
    /// Rows to draw: [`super::RowsParams`] → [`super::Rows`].
    pub const ROWS: &str = "editor.rows";
    /// User input: [`super::InputParams`] → [`super::Effect`].
    pub const INPUT: &str = "editor.input";
    /// Write the file: [`super::SaveParams`] → [`super::Effect`].
    pub const SAVE: &str = "editor.save";
    /// Read the file again: no parameters → [`super::Layout`].
    pub const RELOAD: &str = "editor.reload";
    /// Draw part of a canvas: [`super::TileParams`] → [`super::Tile`].
    pub const TILE: &str = "editor.tile";
}

/// Parameters of [`method::OPEN`]. The request's handle names the document from now on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct OpenParams {
    /// The host loads full cell values before editing previews.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub full_cells: bool,
    /// Whether the host requests an in-memory edit journal for this handle.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub recovery: bool,
    /// Manifest id of the editor.
    pub editor: String,
    /// Local path of the file.
    pub path: String,
}

/// How a document looks: its size, columns and tools. Sent on open and when it changes.
#[expect(
    clippy::struct_excessive_bools,
    reason = "wire format: independent flags of a JSON object"
)]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct Layout {
    /// Edit prompts load full multiline values with editor.cell-text.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cell_text: bool,
    /// Supports editor.view and editor.resume.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub preserve_view: bool,
    /// Stable, versioned format for recovering file edits after process loss.
    /// Leave unset for host-owned text buffers and editors without recovery.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovery_format: Option<String>,
    /// Number of rows (unused by canvas editors).
    #[serde(default)]
    pub rows: u64,
    /// Columns from left to right. At most [`MAX_COLUMNS`]; none for a canvas.
    #[serde(default)]
    pub columns: Vec<Column>,
    /// The document size of a canvas editor (`surface = "canvas"`); `None` for a grid.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub canvas: Option<Canvas>,
    /// Width of the row header column in characters; `0` hides it.
    #[serde(default)]
    pub row_header_width: u16,
    /// Buttons above the grid.
    #[serde(default)]
    pub toolbar: Vec<Tool>,
    /// Text in the tab's status line, for example a size or the cursor offset.
    #[serde(default)]
    pub status: Option<String>,
    /// Where the cursor starts.
    #[serde(default)]
    pub cursor: Selection,
    /// Whether the document has unsaved changes.
    #[serde(default)]
    pub dirty: bool,
    /// Whether the extension moves the cursor itself. Without it, the host handles arrow
    /// keys, Page Up/Down and Home/End and only sends the other keys.
    #[serde(default)]
    pub own_navigation: bool,
    /// The extension checks for external changes itself before writing in place.
    /// Otherwise the host rejects saves when the size or modification time changed.
    #[serde(default)]
    pub own_save_conflicts: bool,
    /// Whether the document can be changed. Read-only documents get no edit input.
    #[serde(default)]
    pub read_only: bool,
    /// Whether the extension wants [`Input::Select`] when the host moves the cursor, for
    /// example to show the cursor offset in the status line. Off by default: no message
    /// per arrow key.
    #[serde(default)]
    pub selection_events: bool,
}

/// One column.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct Column {
    /// Header text; empty hides the header row when every column has none.
    #[serde(default)]
    pub title: String,
    /// Width in characters of the editor font.
    pub width: u16,
    /// Alignment of the cells.
    #[serde(default)]
    pub align: Align,
    /// Gap in characters after this column, for grouping (for example every 8 bytes).
    #[serde(default)]
    pub gap: u8,
}

/// Cell alignment.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Align {
    /// Left.
    #[default]
    Start,
    /// Centered.
    Center,
    /// Right, for numbers.
    End,
}

/// A toolbar button or toggle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct Tool {
    /// Sent back in [`Input::Command`].
    pub id: String,
    /// Button text.
    pub label: String,
    /// Hover text.
    #[serde(default)]
    pub tooltip: Option<String>,
    /// Shown pressed.
    #[serde(default)]
    pub toggled: bool,
    /// Shown but not clickable.
    #[serde(default)]
    pub disabled: bool,
    /// Makes the button open a text field under the toolbar, for example to find or to go to
    /// an offset. Enter sends [`Input::Submit`].
    #[serde(default)]
    pub prompt: Option<Prompt>,
}

/// The text field of a toolbar button.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct Prompt {
    /// Hint in the empty field.
    #[serde(default)]
    pub placeholder: String,
    /// The shortcut that opens the field.
    #[serde(default)]
    pub shortcut: Option<Shortcut>,
    /// Keeps the field open after Enter, for a search that steps through matches. Otherwise
    /// it closes and the grid gets the focus back.
    #[serde(default)]
    pub keep_open: bool,
}

/// Shortcuts a [`Prompt`] can claim in its tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Shortcut {
    /// ⌘F / Ctrl+F.
    Find,
    /// ⌘G / Ctrl+G.
    GoTo,
    /// Typing replaces the cell. Enter, F2 and double-click start with its displayed text.
    Edit,
}

/// A cell position.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Cell {
    /// Row index.
    pub row: u64,
    /// Column index.
    pub column: u16,
}

/// The cursor and the selected range, which spans from `anchor` to `cursor`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct Selection {
    /// Where the cursor is.
    pub cursor: Cell,
    /// Other end of the selection; `None` for no selection.
    #[serde(default)]
    pub anchor: Option<Cell>,
}

/// Parameters of [`method::ROWS`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct RowsParams {
    /// First row.
    pub start: u64,
    /// Number of rows, at most [`MAX_ROWS`].
    pub count: u32,
}

/// Answer to [`method::ROWS`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct Rows {
    /// Rows from the requested start. Fewer than requested at the end of the document.
    pub rows: Vec<Row>,
}

/// One row.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct Row {
    /// Row header text, for example an offset or a line number.
    #[serde(default)]
    pub header: Option<String>,
    /// Cells from the left. Missing cells are empty.
    pub cells: Vec<CellText>,
}

/// What one cell shows.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct CellText {
    /// Single-line text.
    pub text: String,
    /// Original single-line value for the Edit prompt when different from the display text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edit_text: Option<String>,
    /// How it looks.
    #[serde(default, skip_serializing_if = "Style::is_plain")]
    pub style: Style,
}

impl CellText {
    /// A plain cell.
    pub fn plain(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            edit_text: None,
            style: Style::default(),
        }
    }
}

/// Text style from theme colors, so every theme keeps working.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct Style {
    /// Bold text.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bold: bool,
    /// Italic text.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub italic: bool,
    /// Underlined text.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub underline: bool,
    /// Text color.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<Tone>,
    /// Background color.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<Tone>,
}

impl Style {
    /// Whether nothing is set.
    pub fn is_plain(&self) -> bool {
        *self == Self::default()
    }
}

/// A color of the current theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Tone {
    /// Dimmed text.
    Muted,
    /// The theme's accent.
    Accent,
    /// Errors and removed content.
    Danger,
    /// Warnings and changed content.
    Warning,
    /// Success and added content.
    Success,
    /// Search matches.
    Highlight,
}

/// Parameters of [`method::INPUT`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct InputParams {
    /// What the user did.
    pub input: Input,
    /// Cursor and selection when it happened.
    pub selection: Selection,
    /// Rows that fit on screen, for paging with [`Layout::own_navigation`] (0 from older hosts).
    #[serde(default)]
    pub visible_rows: u32,
    /// Canvas editors: the page in the middle of the view, for page tools and paging with
    /// [`CanvasUpdate::reveal`]. `None` for grids and from older hosts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view_page: Option<u32>,
    /// Copy and Cut only. For replies too large for a session message, write
    /// up to [`MAX_CLIPBOARD`] bytes of UTF-8 here and omit [`Effect::clipboard`].
    /// The host owns and removes the file. Absent on older hosts. Since API 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clipboard_path: Option<String>,
}

/// What to remember from a successful input. Omit for navigation and other transient UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
#[non_exhaustive]
pub enum RecoveryAction {
    /// Keep the input with up to 8 KiB of editor-specific state from before the edit.
    Record {
        /// Enough state to interpret this edit independently of skipped navigation.
        context: serde_json::Value,
    },
    /// The user discarded all edits and reloaded the file.
    Reset,
}

/// One step in a new handle's [`method::RESTORE`] request. Never write files, change
/// the clipboard or perform other external actions while applying these steps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
#[non_exhaustive]
pub enum RestoreStep {
    /// Apply the in-memory edit described by this input and its recorded context.
    #[non_exhaustive]
    Edit {
        /// Original confirmed input.
        params: InputParams,
        /// The value supplied by [`RecoveryAction::Record`].
        context: serde_json::Value,
    },
    /// Mark this position in undo history as saved, without performing a save.
    #[non_exhaustive]
    Saved {
        /// Only supplied at the most recent save if its file still matches on disk.
        path: Option<String>,
    },
}

/// Consecutive steps beginning at the original file. Answer with a layout per batch.
/// Reject unknown edits or inconsistent state. A failed handle is discarded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct RestoreParams {
    /// Steps in the order acknowledged by the previous process.
    pub steps: Vec<RestoreStep>,
}

/// Keyboard modifiers.
#[expect(
    clippy::struct_excessive_bools,
    reason = "wire format: independent flags of a JSON object"
)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct Modifiers {
    /// Shift.
    #[serde(default)]
    pub shift: bool,
    /// Control (Command on macOS is reported as `platform`).
    #[serde(default)]
    pub control: bool,
    /// Alt or Option.
    #[serde(default)]
    pub alt: bool,
    /// Command on macOS, Super elsewhere.
    #[serde(default)]
    pub platform: bool,
}

/// User input.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
#[non_exhaustive]
pub enum Input {
    /// A key without text, for example `left`, `pageup`, `backspace`, `delete`, `enter`,
    /// `tab`, `escape` or `insert`.
    #[non_exhaustive]
    Key {
        /// Key name.
        key: String,
        /// Modifiers held.
        #[serde(default)]
        modifiers: Modifiers,
    },
    /// Typed text.
    #[non_exhaustive]
    Text {
        /// The text.
        text: String,
    },
    /// A click on a cell.
    #[non_exhaustive]
    Click {
        /// The cell.
        cell: Cell,
        /// 1 for a click, 2 for a double click.
        count: u8,
        /// Modifiers held.
        #[serde(default)]
        modifiers: Modifiers,
    },
    /// A toolbar button or a command.
    #[non_exhaustive]
    Command {
        /// The tool's id.
        id: String,
    },
    /// Copy the selection: answer with [`Effect::clipboard`].
    Copy,
    /// Cut the selection: answer with [`Effect::clipboard`] and the change.
    Cut,
    /// Paste text.
    #[non_exhaustive]
    Paste {
        /// Clipboard text.
        text: String,
    },
    /// Undo the last change.
    Undo,
    /// Redo the last undone change.
    Redo,
    /// Enter in a toolbar button's [`Prompt`] field.
    #[non_exhaustive]
    Submit {
        /// The tool's id.
        id: String,
        /// The field's text.
        text: String,
        /// Shift was held, for example to find backwards.
        #[serde(default)]
        backwards: bool,
    },
    /// A mouse drag reached `cell` (sent only with [`Layout::own_navigation`]; the host moves
    /// the cursor itself otherwise).
    #[non_exhaustive]
    Drag {
        /// The cell under the pointer.
        cell: Cell,
    },
    /// Select everything (sent only with [`Layout::own_navigation`]).
    SelectAll,
    /// The host moved the cursor or selection (sent only with [`Layout::selection_events`]
    /// and without [`Layout::own_navigation`]); the new selection is in [`InputParams`].
    /// On canvases, [`CanvasUpdate::view_events`] opts into this input for a
    /// change of [`InputParams::view_page`] instead. Since API 1.
    Select,
    /// A press, drag or release of the left button on a canvas (canvas editors only).
    #[non_exhaustive]
    Pointer {
        /// What the pointer did.
        action: PointerAction,
        /// Where, in page coordinates.
        point: CanvasPoint,
        /// 1 for a click, 2 for a double click (on [`PointerAction::Down`]).
        #[serde(default)]
        count: u8,
        /// Modifiers held.
        #[serde(default)]
        modifiers: Modifiers,
    },
    /// The user answered a dialog the extension showed for this document with
    /// [`crate::session::Context::show_for`].
    #[non_exhaustive]
    Answer {
        /// The answer, with the dialog's token.
        answer: crate::dialog::Answer,
    },
}

/// Parameters of [`method::SAVE`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct SaveParams {
    /// Where to write. CresoEdit sends the tab's path, or the new path for Save As; after a
    /// Save As the document belongs to that path, and later saves and reloads use it.
    /// `None` (older hosts) means the file the document was opened or last saved to.
    #[serde(default)]
    pub path: Option<String>,
}

/// Rows that changed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
#[non_exhaustive]
pub enum Changed {
    /// Nothing to draw again.
    #[default]
    Nothing,
    /// Rows from `start`, `count` of them.
    Rows {
        /// First changed row.
        start: u64,
        /// Number of rows.
        count: u64,
    },
    /// Everything, for example after rows were inserted.
    All,
}

/// One replacement in UTF-8 bytes. Both ends must be character boundaries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct Replacement {
    /// Half-open range in the text before this replacement.
    pub range: std::ops::Range<usize>,
    /// New content (empty to delete).
    pub text: String,
}

/// A batch of changes to a host-owned text buffer. Apply in order, each relative
/// to the preceding result. A snapshot starts with a reset and inserts at byte 0.
///
/// Reply with an empty effect until `last`, then update the grid. A response to
/// this notification may never include a transaction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct TextUpdate {
    /// Version after the complete batch. Identical on all its chunks.
    pub revision: u64,
    /// Clear the mirror before applying these replacements.
    pub reset: bool,
    /// Final chunk, including for an empty document.
    pub last: bool,
    /// Sequential changes in this chunk.
    pub edits: Vec<Replacement>,
}

/// One undo step proposed by an editor on [`method::INPUT`]. Wait for the next
/// [`TextUpdate`] before changing the mirror. The host may reject stale requests.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct Transaction {
    /// Version of the last complete [`TextUpdate`].
    pub revision: u64,
    /// Disjoint ranges with strictly increasing starts, all relative to that version.
    pub edits: Vec<Replacement>,
}

/// Answer to [`method::INPUT`], [`method::TEXT`] and [`method::SAVE`]. Unset fields stay as they are.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct Effect {
    /// Optional instruction for file-backed editors with [`Layout::recovery_format`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovery: Option<RecoveryAction>,
    /// Proposed changes for a host-owned text buffer, only in answer to input.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transaction: Option<Transaction>,
    /// Rows to fetch again; [`Changed::All`] also draws every canvas tile again.
    #[serde(default)]
    pub changed: Changed,
    /// Regions to draw again and overlay shapes of a canvas.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub canvas: Option<CanvasUpdate>,
    /// New layout, when the size, columns or tools changed.
    #[serde(default)]
    pub layout: Option<Layout>,
    /// New cursor and selection; the host scrolls the cursor into view.
    #[serde(default)]
    pub selection: Option<Selection>,
    /// New status line.
    #[serde(default)]
    pub status: Option<String>,
    /// Whether the document has unsaved changes now.
    #[serde(default)]
    pub dirty: Option<bool>,
    /// Text for the clipboard (copy and cut), at most [`MAX_CLIPBOARD`] bytes.
    #[serde(default)]
    pub clipboard: Option<String>,
    /// Short message in the status bar.
    #[serde(default)]
    pub message: Option<String>,
    /// Text next to the open prompt field, for example `No results` or `At 0x1F`; empty
    /// clears it.
    #[serde(default)]
    pub prompt_message: Option<String>,
}

/// Whether `text` is a single line of at most [`MAX_TEXT`] bytes.
pub fn valid_text(text: &str) -> bool {
    text.len() <= MAX_TEXT && !text.contains(['\n', '\r'])
}

mod build;
mod canvas;
mod validate;

pub use canvas::{
    Canvas, CanvasPoint, CanvasUpdate, MAX_COORDINATE, MAX_LABEL, MAX_OVERLAYS, MAX_PAGES,
    MAX_REDRAW, MAX_SIDE, MAX_TILE_BYTES, MAX_TILE_SIDE, Overlay, PageSize, PointerAction, Region,
    Surface, Tile, TileFormat, TileParams,
};

#[cfg(test)]
mod tests;
