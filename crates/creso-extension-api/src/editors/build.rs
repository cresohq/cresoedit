//! Constructors and `with_…` methods of the editor types.

use std::ops::Range;
use std::time::Duration;

use super::{
    Align, Canvas, CanvasPoint, CanvasUpdate, Cell, CellText, Changed, Column, Effect,
    FILE_DEADLINE, Input, InputParams, Layout, Modifiers, OpenParams, Overlay, PageSize,
    PointerAction, Prompt, QUICK_DEADLINE, RecoveryAction, Region, Replacement, RestoreParams,
    RestoreStep, Row, Rows, SaveParams, Selection, Shortcut, Style, TextUpdate, Tile, TileFormat,
    TileParams, Tone, Tool, Transaction,
};

impl OpenParams {
    /// Opens the file `path` with the editor `editor`.
    pub fn new(editor: impl Into<String>, path: impl Into<String>) -> Self {
        Self {
            full_cells: false,
            recovery: false,
            editor: editor.into(),
            path: path.into(),
        }
    }
}

with!(OpenParams {
    with_full_cells(full_cells: copy bool),
    with_recovery(recovery: copy bool),
});

impl Layout {
    /// A grid of `rows` rows and `columns`, with everything else at its default.
    pub fn new(rows: u64, columns: Vec<Column>) -> Self {
        Self {
            rows,
            columns,
            ..Self::default()
        }
    }
}

with!(Layout {
    with_cell_text(cell_text: copy bool),
    with_preserve_view(preserve_view: copy bool),
    with_recovery_format(recovery_format: some String),
    with_rows(rows: copy u64),
    with_columns(columns: into Vec<Column>),
    with_canvas(canvas: some Canvas),
    with_row_header_width(row_header_width: copy u16),
    with_toolbar(toolbar: into Vec<Tool>),
    with_status(status: some String),
    with_cursor(cursor: copy Selection),
    with_dirty(dirty: copy bool),
    with_own_navigation(own_navigation: copy bool),
    with_own_save_conflicts(own_save_conflicts: copy bool),
    with_read_only(read_only: copy bool),
    with_selection_events(selection_events: copy bool),
});

impl Column {
    /// A column `width` characters wide with the header `title`, aligned at the start.
    pub fn new(title: impl Into<String>, width: u16) -> Self {
        Self {
            title: title.into(),
            width,
            align: Align::Start,
            gap: 0,
        }
    }
}

with!(Column {
    with_align(align: copy Align),
    with_gap(gap: copy u8),
});

impl Tool {
    /// A plain toolbar button.
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            tooltip: None,
            toggled: false,
            disabled: false,
            prompt: None,
        }
    }
}

with!(Tool {
    with_tooltip(tooltip: some String),
    with_toggled(toggled: copy bool),
    with_disabled(disabled: copy bool),
    with_prompt(prompt: some Prompt),
});

impl Prompt {
    /// A text field with the hint `placeholder`, without a shortcut.
    pub fn new(placeholder: impl Into<String>) -> Self {
        Self {
            placeholder: placeholder.into(),
            ..Self::default()
        }
    }
}

with!(Prompt {
    with_shortcut(shortcut: opt Shortcut),
    with_keep_open(keep_open: copy bool),
});

impl super::RowsParams {
    /// `count` rows from `start`.
    pub const fn new(start: u64, count: u32) -> Self {
        Self { start, count }
    }
}

impl Rows {
    /// An answer with `rows`.
    pub const fn new(rows: Vec<Row>) -> Self {
        Self { rows }
    }
}

impl Row {
    /// A row of `cells` without a header.
    pub const fn new(cells: Vec<CellText>) -> Self {
        Self {
            header: None,
            cells,
        }
    }
}

with!(Row {
    with_header(header: some String),
});

impl CellText {
    /// A plain cell, the same as [`CellText::plain`].
    pub fn new(text: impl Into<String>) -> Self {
        Self::plain(text)
    }
}

with!(CellText {
    with_edit_text(edit_text: some String),
    with_style(style: copy Style),
});

impl Style {
    /// Plain text, the same as `Style::default()`.
    pub const fn new() -> Self {
        Self {
            bold: false,
            italic: false,
            underline: false,
            color: None,
            background: None,
        }
    }
}

with!(Style {
    with_bold(bold: copy bool),
    with_italic(italic: copy bool),
    with_underline(underline: copy bool),
    with_color(color: opt Tone),
    with_background(background: opt Tone),
});

impl InputParams {
    /// `input` at `selection`, without view details.
    pub const fn new(input: Input, selection: Selection) -> Self {
        Self {
            input,
            selection,
            visible_rows: 0,
            view_page: None,
            clipboard_path: None,
        }
    }
}

with!(InputParams {
    with_visible_rows(visible_rows: copy u32),
    with_view_page(view_page: opt u32),
    with_clipboard_path(clipboard_path: some String),
});

impl RestoreParams {
    /// The steps to apply, in order.
    pub const fn new(steps: Vec<RestoreStep>) -> Self {
        Self { steps }
    }
}

impl Modifiers {
    /// No modifier held, the same as `Modifiers::default()`.
    pub const fn new() -> Self {
        Self {
            shift: false,
            control: false,
            alt: false,
            platform: false,
        }
    }
}

with!(Modifiers {
    with_shift(shift: copy bool),
    with_control(control: copy bool),
    with_alt(alt: copy bool),
    with_platform(platform: copy bool),
});

impl SaveParams {
    /// Save to `path`, or with `None` to the file the document belongs to.
    pub const fn new(path: Option<String>) -> Self {
        Self { path }
    }
}

impl Replacement {
    /// Replaces `range` with `text`.
    pub fn new(range: Range<usize>, text: impl Into<String>) -> Self {
        Self {
            range,
            text: text.into(),
        }
    }
}

impl TextUpdate {
    /// A chunk of changes that leads to `revision`.
    pub const fn new(revision: u64, reset: bool, last: bool, edits: Vec<Replacement>) -> Self {
        Self {
            revision,
            reset,
            last,
            edits,
        }
    }
}

impl Transaction {
    /// `edits` relative to the text at `revision`.
    pub const fn new(revision: u64, edits: Vec<Replacement>) -> Self {
        Self { revision, edits }
    }
}

impl Effect {
    /// An effect that changes nothing, the same as `Effect::default()`.
    pub fn new() -> Self {
        Self::default()
    }
}

with!(Effect {
    with_recovery(recovery: some RecoveryAction),
    with_transaction(transaction: some Transaction),
    with_changed(changed: copy Changed),
    with_canvas(canvas: some CanvasUpdate),
    with_layout(layout: some Layout),
    with_selection(selection: opt Selection),
    with_status(status: some String),
    with_dirty(dirty: opt bool),
    with_clipboard(clipboard: some String),
    with_message(message: some String),
    with_prompt_message(prompt_message: some String),
});

impl Canvas {
    /// Several pages from top to bottom.
    pub const fn paged(pages: Vec<PageSize>) -> Self {
        Self {
            width: 0,
            height: 0,
            pages,
        }
    }
}

impl TileParams {
    /// The rectangle `x, y, width, height` of page `page` drawn at `scale`, written to `path`.
    pub fn new(
        page: u32,
        scale: f32,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
        path: impl Into<String>,
    ) -> Self {
        Self {
            page,
            scale,
            x,
            y,
            width,
            height,
            path: path.into(),
        }
    }
}

impl Tile {
    /// A tile written as `format`.
    pub const fn new(format: TileFormat) -> Self {
        Self { format }
    }
}

impl CanvasUpdate {
    /// An update that changes nothing, the same as `CanvasUpdate::default()`.
    pub const fn new() -> Self {
        Self {
            redraw: Vec::new(),
            overlays: None,
            view_events: false,
            reveal: None,
        }
    }

    /// Returns `self` with `overlays` set to `Some(overlays)`: they replace every shape.
    #[must_use]
    pub fn with_overlays(mut self, overlays: Vec<Overlay>) -> Self {
        self.overlays = Some(overlays);
        self
    }
}

with!(CanvasUpdate {
    with_redraw(redraw: into Vec<Region>),
    with_view_events(view_events: copy bool),
    with_reveal(reveal: opt Region),
});

impl Selection {
    /// The cursor at `cursor`, without a selected range.
    pub const fn new(cursor: Cell) -> Self {
        Self {
            cursor,
            anchor: None,
        }
    }
}

with!(Selection {
    with_anchor(anchor: opt Cell),
});

impl Input {
    /// How long the host waits for the answer. Copying can read the entire file, and commands,
    /// submitted fields and dialog answers may search or change all of it.
    pub const fn deadline(&self) -> Duration {
        match self {
            Self::Copy
            | Self::Cut
            | Self::Submit { .. }
            | Self::Command { .. }
            | Self::Answer { .. } => FILE_DEADLINE,
            _ => QUICK_DEADLINE,
        }
    }

    /// [`Input::Key`]: the key `key` with `modifiers` held.
    pub fn key(key: impl Into<String>, modifiers: Modifiers) -> Self {
        Self::Key {
            key: key.into(),
            modifiers,
        }
    }

    /// [`Input::Text`]: typed `text`.
    pub fn text(text: impl Into<String>) -> Self {
        Self::Text { text: text.into() }
    }

    /// [`Input::Click`]: `count` clicks on `cell` with `modifiers` held.
    pub const fn click(cell: Cell, count: u8, modifiers: Modifiers) -> Self {
        Self::Click {
            cell,
            count,
            modifiers,
        }
    }

    /// [`Input::Command`]: the toolbar button or command `id`.
    pub fn command(id: impl Into<String>) -> Self {
        Self::Command { id: id.into() }
    }

    /// [`Input::Paste`]: pasted `text`.
    pub fn paste(text: impl Into<String>) -> Self {
        Self::Paste { text: text.into() }
    }

    /// [`Input::Submit`]: Enter in the prompt field of the tool `id` with `text`.
    pub fn submit(id: impl Into<String>, text: impl Into<String>, backwards: bool) -> Self {
        Self::Submit {
            id: id.into(),
            text: text.into(),
            backwards,
        }
    }

    /// [`Input::Drag`]: a mouse drag reached `cell`.
    pub const fn drag(cell: Cell) -> Self {
        Self::Drag { cell }
    }

    /// [`Input::Pointer`]: the pointer did `action` at `point`.
    pub const fn pointer(
        action: PointerAction,
        point: CanvasPoint,
        count: u8,
        modifiers: Modifiers,
    ) -> Self {
        Self::Pointer {
            action,
            point,
            count,
            modifiers,
        }
    }

    /// [`Input::Answer`]: the user answered a dialog of this document.
    pub const fn answer(answer: crate::dialog::Answer) -> Self {
        Self::Answer { answer }
    }
}

impl RestoreStep {
    /// [`RestoreStep::Edit`]: apply `params` with its recorded `context`.
    pub const fn edit(params: InputParams, context: serde_json::Value) -> Self {
        Self::Edit { params, context }
    }

    /// [`RestoreStep::Saved`]: mark the position as saved, to `path` when it still matches.
    pub const fn saved(path: Option<String>) -> Self {
        Self::Saved { path }
    }
}
