//! CSV Table: a custom editor (`ui.editors`) that shares its text with the text editor
//! (`text_buffer = true`).
//!
//! - CresoEdit owns the text, undo, saving, and the encoding. This program keeps a copy that
//!   follows every change ([`Grid::update`]) and never writes a file.
//! - An edit is a proposal: [`Effect::transaction`] names what to replace. The copy changes only
//!   when CresoEdit sends the new text, also for undo and for typing in the text editor.
//! - Long cells are shortened in the grid and loaded in full when their field opens.
//! - Answers and inputs that are too large for one message travel in parts.

mod table;

use std::collections::HashMap;
use std::ops::Range;

use creso_extension_api::editors::{
    self, Cell, CellText, Changed, Column, Effect, Input, InputParams, Layout, Prompt, Replacement,
    Row, Rows, RowsParams, Selection, Shortcut, TextUpdate, Tool, Transaction, method, transfer,
};
use creso_extension_api::session::{self, Context, Handle, Incoming, Reply, Service};
use serde::Serialize;
use serde::de::DeserializeOwned;

use table::{Table, from_clipboard, to_clipboard};

/// Longer JSON goes out in parts, and a page of rows ends before it.
const WHOLE: usize = 1024 * 1024;
/// Most replacements in one transaction.
const MAX_EDITS: usize = 1024;

/// An open CSV file.
#[derive(Default)]
struct Grid {
    table: Table,
    /// Version of the text in `table`.
    revision: u64,
    /// The rest of an answer that goes out in parts.
    pending: String,
    /// An input that arrives in parts.
    upload: transfer::Receiver,
}

fn decode<T: DeserializeOwned>(params: serde_json::Value) -> Result<T, String> {
    serde_json::from_value(params).map_err(|error| error.to_string())
}

/// One line of at most [`editors::MAX_TEXT`] bytes.
fn preview(value: &str) -> String {
    let line = |text: &str| text.replace(char::is_control, " ");
    if value.len() <= editors::MAX_TEXT {
        return line(value);
    }
    let end = value.floor_char_boundary(editors::MAX_TEXT - "…".len());
    line(value.get(..end).unwrap_or_default()) + "…"
}

/// `A`, `B`, … `Z`, `AA`, …
fn column_name(mut column: usize) -> String {
    let mut name = String::new();
    loop {
        let letter = u8::try_from(column % 26).unwrap_or_default();
        name.insert(0, char::from(b'A' + letter));
        if column < 26 {
            return name;
        }
        column = column / 26 - 1;
    }
}

impl Grid {
    fn columns(&self) -> usize {
        self.table.columns().min(editors::MAX_COLUMNS)
    }

    fn layout(&self) -> Layout {
        let columns = (0..self.columns())
            .map(|column| Column::new(column_name(column), 18).with_gap(2))
            .collect();
        Layout::new(self.table.len() as u64, columns)
            .with_row_header_width(6)
            .with_cell_text(true)
            .with_preserve_view(true)
            .with_toolbar(vec![
                Tool::new("edit", "Edit")
                    .with_prompt(Prompt::new("Cell value").with_shortcut(Shortcut::Edit)),
                Tool::new("row", "+ Row").with_tooltip("Adds a row below the cursor"),
            ])
            .with_status(format!(
                "{} rows   ·   {} columns",
                self.table.len(),
                self.table.columns()
            ))
    }

    fn update(&mut self, update: TextUpdate) -> Effect {
        if let ([edit], false, true) = (update.edits.as_slice(), update.reset, update.last)
            && let Some(row) = self.table.patch(&edit.range, &edit.text)
        {
            self.revision = update.revision;
            return Effect::new().with_changed(Changed::Rows {
                start: row as u64,
                count: 1,
            });
        }
        let mut text = std::mem::take(&mut self.table).into_text();
        if update.reset {
            text.clear();
        }
        for edit in update.edits {
            text.replace_range(edit.range, &edit.text);
        }
        self.revision = update.revision;
        if !update.last {
            // More of the same version follows. Only the text counts until then.
            self.table = Table::unparsed(text);
            return Effect::new();
        }
        self.table = Table::parse(text);
        Effect::new()
            .with_layout(self.layout())
            .with_changed(Changed::All)
    }

    /// A page of rows. It may end early: CresoEdit asks again for the rest.
    fn rows(&self, range: &RowsParams) -> Rows {
        let start = usize::try_from(range.start).unwrap_or(usize::MAX);
        let end = start
            .saturating_add(range.count as usize)
            .min(self.table.len());
        let mut size = 0;
        let mut rows = Vec::new();
        for row in start..end {
            let cells: Vec<_> = self
                .table
                .values(row)
                .take(self.columns())
                .map(|value| CellText::plain(preview(&value)))
                .collect();
            // Twice the text, because JSON escapes quotes, and the names of the fields.
            size += cells.iter().map(|c| 2 * c.text.len() + 64).sum::<usize>();
            if size > WHOLE && !rows.is_empty() {
                break;
            }
            rows.push(Row::new(cells).with_header((row + 1).to_string()));
        }
        Rows::new(rows)
    }

    /// The selected rows and columns.
    fn block(&self, selection: Selection) -> (Range<usize>, Range<usize>) {
        let (cursor, anchor) = (
            selection.cursor,
            selection.anchor.unwrap_or(selection.cursor),
        );
        let row = |cell: Cell| usize::try_from(cell.row).unwrap_or(usize::MAX);
        let column = |cell: Cell| usize::from(cell.column);
        (
            row(cursor).min(row(anchor))..(row(cursor).max(row(anchor)) + 1).min(self.table.len()),
            column(cursor).min(column(anchor))
                ..(column(cursor).max(column(anchor)) + 1).min(self.columns()),
        )
    }

    /// Proposes to write `lines` of values from the first selected cell on.
    fn write(
        &self,
        selection: Selection,
        lines: impl IntoIterator<Item = Vec<String>>,
    ) -> Result<Effect, String> {
        let (rows, columns) = self.block(selection);
        let mut edits = Vec::new();
        for (offset, values) in lines.into_iter().enumerate() {
            let (range, text) = self
                .table
                .set(rows.start + offset, columns.start, &values)
                .ok_or("There are not enough rows. Add some first.")?;
            if self.table.differs(&range, &text) {
                edits.push(Replacement::new(range, text));
            }
        }
        self.propose(edits)
    }

    fn propose(&self, edits: Vec<Replacement>) -> Result<Effect, String> {
        if edits.is_empty() {
            return Ok(Effect::new());
        }
        if edits.len() > MAX_EDITS {
            return Err(format!("Change at most {MAX_EDITS} rows at once."));
        }
        Ok(Effect::new().with_transaction(Transaction::new(self.revision, edits)))
    }

    /// Proposes to write `value` to every selected cell.
    fn fill(&self, selection: Selection, value: &str) -> Result<Effect, String> {
        let (rows, columns) = self.block(selection);
        self.write(
            selection,
            rows.map(|_| vec![value.to_owned(); columns.len()]),
        )
    }

    fn copy(&self, selection: Selection) -> String {
        let (rows, columns) = self.block(selection);
        let values = |row| columns.clone().map(|c| self.table.value(row, c)).collect();
        to_clipboard(&rows.map(values).collect::<Vec<_>>())
    }

    fn input(&self, params: &InputParams) -> Result<Effect, String> {
        let selection = params.selection;
        match &params.input {
            Input::Submit { id, text, .. } if id == "edit" => {
                self.write(Selection::new(selection.cursor), [vec![text.clone()]])
            }
            Input::Paste { text, .. } => match from_clipboard(text).as_slice() {
                // One value goes into every selected cell.
                [row] if row.len() == 1 => self.fill(selection, &row.concat()),
                rows => self.write(selection, rows.iter().cloned()),
            },
            Input::Key { key, .. } if matches!(key.as_str(), "delete" | "backspace") => {
                self.fill(selection, "")
            }
            Input::Copy => Ok(Effect::new().with_clipboard(self.copy(selection))),
            Input::Cut => Ok(self
                .fill(selection, "")?
                .with_clipboard(self.copy(selection))),
            Input::Command { id, .. } if id == "row" => {
                let row = usize::try_from(selection.cursor.row).unwrap_or(usize::MAX);
                let (range, text) = self.table.insert_below(row);
                self.propose(vec![Replacement::new(range, text)])
            }
            _ => Ok(Effect::new()),
        }
    }

    /// `value`, or its first part when it is too large for one message.
    fn long(&mut self, value: &impl Serialize) -> Result<Reply, String> {
        self.pending = serde_json::to_string(value).map_err(|error| error.to_string())?;
        if self.pending.len() > WHOLE {
            return Ok(Reply::encode(&transfer::part(&self.pending, 0)?));
        }
        Ok(Reply::encode(value))
    }

    fn call(&mut self, name: &str, params: serde_json::Value) -> Result<Reply, String> {
        Ok(match name {
            method::TEXT => Reply::encode(&self.update(decode(params)?)),
            method::ROWS => Reply::encode(&self.rows(&decode(params)?)),
            method::INPUT => {
                let effect = self.input(&decode(params)?)?;
                self.long(&effect)?
            }
            method::INPUT_PART => {
                let part: transfer::Part = decode(params)?;
                if part.offset == 0 {
                    self.upload = transfer::Receiver::default();
                }
                let Some(json) = self.upload.push(part)? else {
                    return Ok(Reply::Value(serde_json::Value::Null));
                };
                let params = serde_json::from_str(&json).map_err(|error| error.to_string())?;
                let effect = self.input(&params)?;
                self.long(&effect)?
            }
            method::CHUNK => Reply::encode(&transfer::part(&self.pending, decode(params)?)?),
            method::CELL_TEXT => {
                let cell: Cell = decode(params)?;
                let row = usize::try_from(cell.row).unwrap_or(usize::MAX);
                self.long(&self.table.value(row, usize::from(cell.column)))?
            }
            // Before the user switches to the text, and after coming back.
            method::VIEW => Reply::encode(&params.to_string()),
            method::RESUME => {
                let (selection, top): (Selection, u64) =
                    serde_json::from_str(&decode::<String>(params)?)
                        .map_err(|error| error.to_string())?;
                // The text may be shorter by then.
                let last = Cell {
                    row: (self.table.len() as u64).saturating_sub(1),
                    column: u16::try_from(self.columns() - 1).unwrap_or(u16::MAX),
                };
                let inside = |cell: Cell| Cell {
                    row: cell.row.min(last.row),
                    column: cell.column.min(last.column),
                };
                let mut kept = Selection::new(inside(selection.cursor));
                kept.anchor = selection.anchor.map(inside);
                let effect = Effect::new()
                    .with_layout(self.layout())
                    .with_selection(kept);
                Reply::encode(&(effect, top.min(last.row)))
            }
            other => return Err(format!("Unknown method {other}")),
        })
    }
}

#[derive(Default)]
struct CsvTable {
    grids: HashMap<Handle, Grid>,
}

impl Service for CsvTable {
    fn call(&mut self, _context: &mut Context<'_>, request: Incoming) -> Reply {
        let Some(handle) = request.handle else {
            return Reply::Error("Expected a document handle".into());
        };
        if request.method == method::OPEN {
            // The text follows with `editor.text`, with edits that are not saved yet.
            let grid = Grid::default();
            let layout = grid.layout();
            self.grids.insert(handle, grid);
            return Reply::encode(&layout);
        }
        self.grids
            .get_mut(&handle)
            .ok_or_else(|| "This file is not open".to_owned())
            .and_then(|grid| grid.call(&request.method, request.params))
            .unwrap_or_else(Reply::Error)
    }

    fn release(&mut self, handle: Handle) {
        self.grids.remove(&handle);
    }
}

fn main() -> std::io::Result<()> {
    session::serve(&[editors::CAPABILITY], CsvTable::default())
}

#[cfg(test)]
mod tests;
