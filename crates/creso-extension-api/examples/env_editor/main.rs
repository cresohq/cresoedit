//! Env Editor: a custom editor (`ui.editors`) that shows `.env` files as a Key / Value grid.
//!
//! - Typing appends to the cell under the cursor, Backspace removes its last character and
//!   Delete clears it. Enter or the **Add Variable** button adds a row below the cursor.
//! - Comments and blank lines stay where they are and are not editable.
//! - Undo and redo keep whole snapshots: `.env` files are small.
//! - The extension reads and writes the file itself; CresoEdit only draws the rows it asks for.

use std::collections::HashMap;

use creso_extension_api::editors::{
    self, Align, CellText, Changed, Column, Effect, Input, InputParams, Layout, OpenParams, Row,
    Rows, RowsParams, SaveParams, Selection, Style, Tone, Tool, method,
};
use creso_extension_api::session::{self, Context, Handle, Incoming, Reply, Service};
use serde::Serialize;

/// One line of the file.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Line {
    /// `KEY=value`.
    Variable { key: String, value: String },
    /// A comment or blank line, kept as it was.
    Other(String),
}

/// An open `.env` file.
#[derive(Debug, Default)]
struct EnvFile {
    path: String,
    lines: Vec<Line>,
    undo: Vec<Vec<Line>>,
    redo: Vec<Vec<Line>>,
    saved: Vec<Line>,
}

fn parse(text: &str) -> Vec<Line> {
    text.lines()
        .map(|line| {
            let trimmed = line.trim_start();
            match line.split_once('=') {
                Some((key, value)) if !trimmed.starts_with('#') && !key.trim().is_empty() => {
                    Line::Variable {
                        key: key.trim().to_owned(),
                        value: value.to_owned(),
                    }
                }
                _ => Line::Other(line.to_owned()),
            }
        })
        .collect()
}

fn serialize(lines: &[Line]) -> String {
    lines.iter().fold(String::new(), |mut text, line| {
        match line {
            Line::Variable { key, value } => {
                text.push_str(key);
                text.push('=');
                text.push_str(value);
            }
            Line::Other(raw) => text.push_str(raw),
        }
        text.push('\n');
        text
    })
}

impl EnvFile {
    fn dirty(&self) -> bool {
        self.lines != self.saved
    }

    fn layout(&self) -> Layout {
        let column = |title: &str, width| Column {
            title: title.into(),
            width,
            align: Align::Start,
            gap: 2,
        };
        Layout {
            rows: self.lines.len() as u64,
            columns: vec![column("Key", 28), column("Value", 60)],
            row_header_width: 4,
            toolbar: vec![Tool {
                id: "add".into(),
                label: "Add Variable".into(),
                tooltip: Some("Adds a row below the cursor".into()),
                toggled: false,
                disabled: false,
                prompt: None,
            }],
            status: Some(self.status()),
            dirty: self.dirty(),
            ..Layout::default()
        }
    }

    fn status(&self) -> String {
        let count = self
            .lines
            .iter()
            .filter(|line| matches!(line, Line::Variable { .. }))
            .count();
        format!("{count} variables")
    }

    fn row(&self, index: usize) -> Option<Row> {
        let line = self.lines.get(index)?;
        let cells = match line {
            Line::Variable { key, value } => vec![
                CellText {
                    edit_text: None,
                    text: key.clone(),
                    style: Style {
                        bold: true,
                        ..Style::default()
                    },
                },
                CellText::plain(value.clone()),
            ],
            Line::Other(raw) => vec![CellText {
                edit_text: None,
                text: raw.clone(),
                style: Style {
                    color: Some(Tone::Muted),
                    italic: true,
                    ..Style::default()
                },
            }],
        };
        Some(Row {
            header: Some((index + 1).to_string()),
            cells,
        })
    }

    /// The text of a cell, when it is an editable variable cell.
    fn cell_mut(&mut self, selection: Selection) -> Option<&mut String> {
        let index = usize::try_from(selection.cursor.row).ok()?;
        match self.lines.get_mut(index)? {
            Line::Variable { key, value } => Some(if selection.cursor.column == 0 {
                key
            } else {
                value
            }),
            Line::Other(_) => None,
        }
    }

    /// Changes the file and remembers the previous state for undo.
    fn edit(&mut self, change: impl FnOnce(&mut Self) -> bool) -> bool {
        let before = self.lines.clone();
        if !change(self) {
            return false;
        }
        self.undo.push(before);
        self.redo.clear();
        true
    }

    fn input(&mut self, params: InputParams) -> Effect {
        let selection = params.selection;
        let row = selection.cursor.row;
        let one_row = Changed::Rows {
            start: row,
            count: 1,
        };
        let (changed, layout) = match params.input {
            Input::Text { text } | Input::Paste { text } => {
                let changed = self.edit(|file| {
                    file.cell_mut(selection)
                        .map(|cell| cell.push_str(&text))
                        .is_some()
                });
                (changed.then_some(one_row), false)
            }
            Input::Key { key, .. } if key == "backspace" => {
                let changed =
                    self.edit(|file| file.cell_mut(selection).and_then(String::pop).is_some());
                (changed.then_some(one_row), false)
            }
            Input::Key { key, .. } if key == "delete" => {
                let changed = self.edit(|file| {
                    file.cell_mut(selection)
                        .filter(|cell| !cell.is_empty())
                        .map(String::clear)
                        .is_some()
                });
                (changed.then_some(one_row), false)
            }
            Input::Key { key, .. } if key == "enter" => (Some(self.add_row(row)), true),
            Input::Command { id } if id == "add" => (Some(self.add_row(row)), true),
            Input::Undo | Input::Redo => {
                let (from, to) = if params.input == Input::Undo {
                    (&mut self.undo, &mut self.redo)
                } else {
                    (&mut self.redo, &mut self.undo)
                };
                match from.pop() {
                    Some(lines) => {
                        to.push(std::mem::replace(&mut self.lines, lines));
                        (Some(Changed::All), true)
                    }
                    None => (None, false),
                }
            }
            Input::Copy => {
                let text = self.cell_mut(selection).map(|cell| cell.clone());
                return Effect {
                    clipboard: text,
                    ..Effect::default()
                };
            }
            _ => (None, false),
        };
        let Some(changed) = changed else {
            return Effect::default();
        };
        Effect {
            changed,
            layout: layout.then(|| self.layout()),
            status: Some(self.status()),
            dirty: Some(self.dirty()),
            ..Effect::default()
        }
    }

    fn add_row(&mut self, after: u64) -> Changed {
        let index =
            usize::try_from(after).map_or(self.lines.len(), |row| (row + 1).min(self.lines.len()));
        self.edit(|file| {
            file.lines.insert(
                index,
                Line::Variable {
                    key: "NEW_VARIABLE".into(),
                    value: String::new(),
                },
            );
            true
        });
        Changed::All
    }
}

#[derive(Debug, Default)]
struct EnvEditor {
    files: HashMap<Handle, EnvFile>,
}

fn reply(value: &impl Serialize) -> Reply {
    serde_json::to_value(value).map_or_else(|error| Reply::Error(error.to_string()), Reply::Value)
}

fn params<T: serde::de::DeserializeOwned>(request: &Incoming) -> Result<T, Reply> {
    serde_json::from_value(request.params.clone()).map_err(|error| Reply::Error(error.to_string()))
}

impl EnvEditor {
    fn open(&mut self, handle: Handle, request: &Incoming) -> Result<Reply, Reply> {
        let open: OpenParams = params(request)?;
        let text =
            std::fs::read_to_string(&open.path).map_err(|error| Reply::Error(error.to_string()))?;
        let lines = parse(&text);
        let file = EnvFile {
            path: open.path,
            saved: lines.clone(),
            lines,
            ..EnvFile::default()
        };
        let layout = file.layout();
        self.files.insert(handle, file);
        Ok(reply(&layout))
    }

    fn handle(&mut self, handle: Handle, request: &Incoming) -> Result<Reply, Reply> {
        if request.method == method::OPEN {
            return self.open(handle, request);
        }
        let file = self
            .files
            .get_mut(&handle)
            .ok_or_else(|| Reply::Error("This file is not open".into()))?;
        match request.method.as_str() {
            method::ROWS => {
                let range: RowsParams = params(request)?;
                let start = usize::try_from(range.start).unwrap_or(usize::MAX);
                let rows = (start..start.saturating_add(range.count as usize))
                    .map_while(|index| file.row(index))
                    .collect();
                Ok(reply(&Rows { rows }))
            }
            method::INPUT => Ok(reply(&file.input(params(request)?))),
            method::SAVE => {
                let save: SaveParams = params(request)?;
                let path = save.path.unwrap_or_else(|| file.path.clone());
                std::fs::write(&path, serialize(&file.lines))
                    .map_err(|error| Reply::Error(error.to_string()))?;
                file.path = path;
                file.saved = file.lines.clone();
                Ok(reply(&Effect {
                    dirty: Some(false),
                    ..Effect::default()
                }))
            }
            method::RELOAD => {
                let text = std::fs::read_to_string(&file.path)
                    .map_err(|error| Reply::Error(error.to_string()))?;
                file.lines = parse(&text);
                file.saved = file.lines.clone();
                file.undo.clear();
                file.redo.clear();
                Ok(reply(&file.layout()))
            }
            other => Err(Reply::Error(format!("Unknown method {other}"))),
        }
    }
}

impl Service for EnvEditor {
    fn call(&mut self, _context: &mut Context<'_>, request: Incoming) -> Reply {
        let Some(handle) = request.handle else {
            return Reply::Error("Expected a document handle".into());
        };
        self.handle(handle, &request).unwrap_or_else(|error| error)
    }

    fn release(&mut self, handle: Handle) {
        self.files.remove(&handle);
    }
}

fn main() -> std::io::Result<()> {
    session::serve(&[editors::CAPABILITY], EnvEditor::default())
}

#[cfg(test)]
mod tests;
