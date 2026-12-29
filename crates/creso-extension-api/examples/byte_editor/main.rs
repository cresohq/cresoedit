//! Byte Editor: a custom editor (`ui.editors`) for binary files (`binary = true`). It shows 16
//! bytes per row and types over them with hex digits.
//!
//! - It reads only the rows CresoEdit asks for, so a file of any size opens at once.
//! - **Go to Offset** is a toolbar button with a text field.
//! - Saving streams the file through the SDK's crash-safe save.
//! - Unsaved edits survive a crash of this program: every edit is recorded with what is needed
//!   to repeat it ([`RecoveryAction::Record`]), and `editor.restore` repeats them.

mod file;

use std::collections::HashMap;
use std::fmt::Display;
use std::path::PathBuf;

use creso_extension_api::editors::{
    self, Cell, CellText, Changed, Column, Effect, Input, InputParams, Layout, OpenParams, Prompt,
    RecoveryAction, RestoreParams, RestoreStep, Row, Rows, RowsParams, SaveParams, Selection,
    Shortcut, Style, Tone, Tool, method,
};
use creso_extension_api::session::{self, Context, Handle, Incoming, Reply, Service};
use serde::de::DeserializeOwned;

use file::{Bytes, Edit};

/// Bytes per row.
const COLUMNS: usize = 16;
const ROW: u64 = COLUMNS as u64;

/// An open file.
struct Document {
    bytes: Bytes,
    /// The byte whose first digit was typed. The next digit there is its second one.
    half: Option<u64>,
    /// Whether CresoEdit keeps edits for a restart of this program.
    recovery: bool,
}

fn text(error: impl Display) -> String {
    error.to_string()
}

fn decode<T: DeserializeOwned>(params: serde_json::Value) -> Result<T, String> {
    serde_json::from_value(params).map_err(text)
}

fn cell(offset: u64) -> Selection {
    Selection::new(Cell {
        row: offset / ROW,
        column: u16::try_from(offset % ROW).unwrap_or_default(),
    })
}

/// `0x1f` or `31`.
fn parse_offset(text: &str) -> Option<u64> {
    let text = text.trim();
    text.strip_prefix("0x").map_or_else(
        || text.parse().ok(),
        |digits| u64::from_str_radix(digits, 16).ok(),
    )
}

impl Document {
    fn layout(&self) -> Layout {
        let mut columns: Vec<_> = (0..ROW)
            .map(|column| Column::new(format!("{column:02X}"), 2).with_gap(1))
            .collect();
        columns.push(Column::new("Text", 16).with_gap(2));
        let layout = Layout::new(self.bytes.len().div_ceil(ROW).max(1), columns)
            .with_row_header_width(12)
            .with_toolbar(vec![Tool::new("goto", "Go to Offset").with_prompt(
                Prompt::new("Offset, for example 0x1f").with_shortcut(Shortcut::GoTo),
            )])
            .with_status(format!("{} bytes", self.bytes.len()))
            .with_selection_events(true)
            .with_dirty(self.bytes.dirty());
        if self.recovery {
            layout.with_recovery_format("bytes-1")
        } else {
            layout
        }
    }

    fn rows(&self, range: &RowsParams) -> Result<Rows, String> {
        let start = range.start.saturating_mul(ROW);
        let count = (range.count as usize).min(editors::MAX_ROWS) * COLUMNS;
        let bytes = self.bytes.read(start, count).map_err(text)?;
        let rows = bytes.chunks(COLUMNS).zip(range.start..);
        let rows = rows.map(|(bytes, row)| {
            let mut cells: Vec<_> = bytes
                .iter()
                .map(|byte| CellText::plain(format!("{byte:02X}")))
                .collect();
            cells.resize(COLUMNS, CellText::plain(""));
            let readable: String = bytes
                .iter()
                .map(|byte| match byte {
                    b' '..=b'~' => char::from(*byte),
                    _ => '.',
                })
                .collect();
            cells.push(CellText::new(readable).with_style(Style::new().with_color(Tone::Muted)));
            Row::new(cells).with_header(format!("{:08X}", row * ROW))
        });
        Ok(Rows::new(rows.collect()))
    }

    /// The effect of a change of the byte at `offset`.
    fn changed(&self, offset: u64) -> Effect {
        Effect::new()
            .with_changed(Changed::Rows {
                start: offset / ROW,
                count: 1,
            })
            .with_dirty(self.bytes.dirty())
    }

    /// Writes one hex digit to the byte at the cursor.
    fn digit(&mut self, cursor: Cell, digit: u8, second: bool) -> Result<Effect, String> {
        let offset = cursor.row * ROW + u64::from(cursor.column);
        if u64::from(cursor.column) >= ROW || offset >= self.bytes.len() {
            return Ok(Effect::new());
        }
        let before = self.bytes.read(offset, 1).map_err(text)?;
        let before = *before
            .first()
            .ok_or("Another program made the file shorter")?;
        let after = if second {
            before & 0xf0 | digit
        } else {
            before & 0x0f | digit << 4
        };
        self.bytes.edit(Edit {
            offset,
            before,
            after,
        });
        self.half = (!second).then_some(offset);
        let next = (offset + u64::from(second)).min(self.bytes.len() - 1);
        Ok(self
            .changed(offset)
            .with_selection(cell(next))
            .with_recovery(RecoveryAction::Record {
                context: second.into(),
            }))
    }

    fn input(&mut self, params: &InputParams) -> Result<Effect, String> {
        let cursor = params.selection.cursor;
        let offset = cursor.row * ROW + u64::from(cursor.column);
        match &params.input {
            Input::Text { text: typed, .. } => {
                let Some(digit) = hex_digit(typed) else {
                    return Ok(Effect::new().with_message("Type a hex digit: 0–9 or A–F"));
                };
                self.digit(cursor, digit, self.half == Some(offset))
            }
            Input::Undo | Input::Redo => {
                self.half = None;
                let offset = if params.input == Input::Undo {
                    self.bytes.undo()
                } else {
                    self.bytes.redo()
                };
                Ok(offset.map_or_else(Effect::new, |offset| {
                    self.changed(offset)
                        .with_selection(cell(offset))
                        .with_recovery(RecoveryAction::Record {
                            context: serde_json::Value::Null,
                        })
                }))
            }
            // Keys that move the cursor arrive as `Select`, the mouse as `Click`.
            Input::Select | Input::Click { .. } => {
                // Typing goes on with the first digit after the cursor was somewhere else.
                self.half = self.half.filter(|half| *half == offset);
                Ok(Effect::new())
            }
            Input::Submit { text, .. } => Ok(match parse_offset(text) {
                Some(offset) if offset < self.bytes.len() => {
                    self.half = None;
                    Effect::new().with_selection(cell(offset))
                }
                _ => Effect::new().with_message("There is no such offset in this file"),
            }),
            _ => Ok(Effect::new()),
        }
    }

    /// Repeats the edits a previous process confirmed. CresoEdit opens the file as it was before
    /// the first of them, also when it was saved in between.
    fn restore(&mut self, params: RestoreParams) -> Result<(), String> {
        for step in params.steps {
            match step {
                RestoreStep::Edit {
                    params, context, ..
                } => match &params.input {
                    Input::Text { text, .. } => {
                        let digit = hex_digit(text).ok_or("Unknown edit")?;
                        self.digit(params.selection.cursor, digit, decode(context)?)?;
                    }
                    Input::Undo | Input::Redo => {
                        self.input(&params)?;
                    }
                    _ => return Err("Unknown edit".into()),
                },
                RestoreStep::Saved {
                    path: Some(path), ..
                } => self.bytes.saved_as(path.as_ref()).map_err(text)?,
                RestoreStep::Saved { path: None, .. } => self.bytes.mark_saved(),
                _ => return Err("Unknown step".into()),
            }
        }
        Ok(())
    }

    fn call(&mut self, name: &str, params: serde_json::Value) -> Result<Reply, String> {
        Ok(match name {
            method::ROWS => Reply::encode(&self.rows(&decode(params)?)?),
            method::INPUT => Reply::encode(&self.input(&decode(params)?)?),
            method::SAVE => {
                let save: SaveParams = decode(params)?;
                let path = save
                    .path
                    .map_or_else(|| self.bytes.path().to_owned(), PathBuf::from);
                self.bytes.save(&path).map_err(text)?;
                Reply::encode(&Effect::new().with_dirty(false))
            }
            method::RELOAD => {
                self.bytes = Bytes::open(self.bytes.path()).map_err(text)?;
                self.half = None;
                Reply::encode(&self.layout())
            }
            method::RESTORE => {
                self.restore(decode(params)?)?;
                Reply::encode(&self.layout())
            }
            other => return Err(format!("Unknown method {other}")),
        })
    }
}

fn hex_digit(text: &str) -> Option<u8> {
    let mut letters = text.chars();
    let digit = letters.next()?.to_digit(16)?;
    letters
        .next()
        .is_none()
        .then_some(u8::try_from(digit).ok()?)
}

#[derive(Default)]
struct ByteEditor {
    documents: HashMap<Handle, Document>,
}

impl ByteEditor {
    fn request(&mut self, request: Incoming) -> Result<Reply, String> {
        let handle = request.handle.ok_or("Expected a document handle")?;
        if request.method == method::OPEN {
            let open: OpenParams = decode(request.params)?;
            let document = Document {
                bytes: Bytes::open(open.path.as_ref()).map_err(text)?,
                half: None,
                recovery: open.recovery,
            };
            let layout = document.layout();
            self.documents.insert(handle, document);
            return Ok(Reply::encode(&layout));
        }
        self.documents
            .get_mut(&handle)
            .ok_or("This file is not open")?
            .call(&request.method, request.params)
    }
}

impl Service for ByteEditor {
    fn call(&mut self, _context: &mut Context<'_>, request: Incoming) -> Reply {
        self.request(request).unwrap_or_else(Reply::Error)
    }

    fn release(&mut self, handle: Handle) {
        self.documents.remove(&handle);
    }
}

fn main() -> std::io::Result<()> {
    session::serve(&[editors::CAPABILITY], ByteEditor::default())
}

#[cfg(test)]
mod tests;
