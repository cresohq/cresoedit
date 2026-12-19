//! A custom editor for the tests: a grid of `ROWS` rows and two columns whose cells read
//! `r<row>c<column>` until typed over. Editor `broken` answers with an invalid layout; opening
//! `crash.grid` ends the process. Editor `canvas` draws one 300 × 200 page in tiles whose red
//! channel is the page index; page 8 writes too many bytes and page 9 too few.

use std::collections::HashMap;

use creso_extension_api::editors::{
    self, CellText, Changed, Column, Effect, Input, InputParams, Layout, OpenParams, Row, Rows,
    RowsParams, SaveParams, method,
};
use creso_extension_api::session::{self, Context, Handle, Incoming, Reply, Service};

const ROWS: u64 = 100_000;

#[derive(Default)]
struct Document {
    path: String,
    cells: HashMap<(u64, u16), String>,
    undo: Vec<((u64, u16), Option<String>)>,
}

impl Document {
    fn cell(&self, row: u64, column: u16) -> String {
        self.cells
            .get(&(row, column))
            .cloned()
            .unwrap_or_else(|| format!("r{row}c{column}"))
    }
}

#[derive(Default)]
struct Editors {
    documents: HashMap<Handle, Document>,
}

fn layout(dirty: bool) -> Layout {
    let column = |title: &str| Column {
        title: title.into(),
        width: 10,
        align: editors::Align::Start,
        gap: 0,
    };
    Layout {
        rows: ROWS,
        columns: vec![column("A"), column("B")],
        row_header_width: 6,
        dirty,
        ..Layout::default()
    }
}

/// Writes a tile whose red channel is the page index (page 8 too long, page 9 too short).
fn tile(params: serde_json::Value) -> Reply {
    let Ok(params) = serde_json::from_value::<editors::TileParams>(params) else {
        return Reply::Error("bad tile".into());
    };
    let pixels = (params.width * params.height) as usize;
    let length = match params.page {
        8 => usize::try_from(editors::MAX_TILE_BYTES).unwrap_or(usize::MAX) + 1,
        9 => pixels * 4 - 1,
        _ => pixels * 4,
    };
    let red = u8::try_from(params.page).unwrap_or(u8::MAX);
    let bytes: Vec<u8> = [red, 2, 3, 255].into_iter().cycle().take(length).collect();
    match std::fs::write(&params.path, bytes) {
        Ok(()) => reply(&editors::Tile {
            format: editors::TileFormat::Rgba,
        }),
        Err(error) => Reply::Error(error.to_string()),
    }
}

fn reply(value: &impl serde::Serialize) -> Reply {
    serde_json::to_value(value).map_or_else(|error| Reply::Error(error.to_string()), Reply::Value)
}

impl Editors {
    fn input(document: &mut Document, params: InputParams) -> Effect {
        let cell = params.selection.cursor;
        let key = (cell.row, cell.column);
        let changed = Changed::Rows {
            start: cell.row,
            count: 1,
        };
        match params.input {
            Input::Text { text } => {
                let before = document.cells.insert(key, text);
                document.undo.push((key, before));
                Effect {
                    changed,
                    dirty: Some(true),
                    ..Effect::default()
                }
            }
            Input::Undo => match document.undo.pop() {
                Some((key, before)) => {
                    match before {
                        Some(text) => document.cells.insert(key, text),
                        None => document.cells.remove(&key),
                    };
                    Effect {
                        changed: Changed::Rows {
                            start: key.0,
                            count: 1,
                        },
                        dirty: Some(true),
                        ..Effect::default()
                    }
                }
                None => Effect::default(),
            },
            Input::Copy => Effect {
                clipboard: Some(document.cell(cell.row, cell.column)),
                ..Effect::default()
            },
            _ => Effect {
                message: Some("ignored".into()),
                ..Effect::default()
            },
        }
    }
}

impl Service for Editors {
    fn call(&mut self, _context: &mut Context<'_>, request: Incoming) -> Reply {
        let Some(handle) = request.handle else {
            return Reply::Error("missing handle".into());
        };
        match request.method.as_str() {
            method::OPEN => {
                let Ok(params) = serde_json::from_value::<OpenParams>(request.params) else {
                    return Reply::Error("bad open".into());
                };
                if params.editor == "broken" {
                    return reply(&Layout::default());
                }
                if params.editor == "canvas" {
                    return reply(&Layout {
                        canvas: Some(editors::Canvas::single(300, 200)),
                        ..Layout::default()
                    });
                }
                if params.path == "crash.grid" {
                    // Unwinds out of `main` (exit status 101, no panic message): the host sees
                    // a crash like with `abort()`, but the system writes no core dump.
                    std::panic::resume_unwind(Box::new("crash requested"));
                }
                self.documents.insert(
                    handle,
                    Document {
                        path: params.path,
                        ..Document::default()
                    },
                );
                reply(&layout(false))
            }
            method::ROWS => {
                let (Some(document), Ok(params)) = (
                    self.documents.get(&handle),
                    serde_json::from_value::<RowsParams>(request.params),
                ) else {
                    return Reply::Error("unknown document".into());
                };
                let end = params
                    .start
                    .saturating_add(u64::from(params.count))
                    .min(ROWS);
                let rows = (params.start..end)
                    .map(|row| Row {
                        header: Some(row.to_string()),
                        cells: (0..2)
                            .map(|column| CellText::plain(document.cell(row, column)))
                            .collect(),
                    })
                    .collect();
                // Encoded directly, like the Hex Editor, so both reply kinds stay covered.
                Reply::encode(&Rows { rows })
            }
            method::INPUT => {
                let (Some(document), Ok(params)) = (
                    self.documents.get_mut(&handle),
                    serde_json::from_value::<InputParams>(request.params),
                ) else {
                    return Reply::Error("unknown document".into());
                };
                reply(&Self::input(document, params))
            }
            method::SAVE => {
                let (Some(document), Ok(params)) = (
                    self.documents.get_mut(&handle),
                    serde_json::from_value::<SaveParams>(request.params),
                ) else {
                    return Reply::Error("unknown document".into());
                };
                let path = params.path.unwrap_or_else(|| document.path.clone());
                let mut cells: Vec<_> = document.cells.iter().collect();
                cells.sort();
                let text =
                    cells
                        .into_iter()
                        .fold(String::new(), |mut text, ((row, column), cell)| {
                            use std::fmt::Write as _;
                            let _ = writeln!(text, "{row},{column},{cell}");
                            text
                        });
                match std::fs::write(&path, text) {
                    Ok(()) => {
                        document.path.clone_from(&path);
                        // Undo keeps working after a save, as in a real editor.
                        reply(&Effect {
                            dirty: Some(false),
                            ..Effect::default()
                        })
                    }
                    Err(error) => Reply::Error(error.to_string()),
                }
            }
            method::TILE => tile(request.params),
            method::RELOAD => {
                if let Some(document) = self.documents.get_mut(&handle) {
                    document.cells.clear();
                    document.undo.clear();
                }
                reply(&layout(false))
            }
            other => Reply::Error(format!("unknown method {other}")),
        }
    }

    fn release(&mut self, handle: Handle) {
        self.documents.remove(&handle);
    }
}

fn main() -> std::io::Result<()> {
    session::serve(&[editors::CAPABILITY], Editors::default())
}
