//! Shared text tables and file-backed Excel workbooks.
mod edit;
mod grid;
mod table;
mod view;
mod workbook;

use creso_extension_api::editors::{self, OpenParams, method};
use creso_extension_api::session::{self, Context, Handle, Incoming, Reply, Service};
use grid::Grid;
use std::collections::HashMap;
use std::path::Path;

enum Document {
    Table(Grid),
    Workbook(Box<workbook::Book>),
}

#[derive(Default)]
struct Tables {
    uploads: HashMap<Handle, editors::transfer::Receiver>,
    pending: HashMap<Handle, String>,
    documents: HashMap<Handle, Document>,
}

fn reply(value: &impl serde::Serialize) -> Result<Reply, String> {
    let encoded = serde_json::to_value(value).map_err(|e| e.to_string())?;
    if serde_json::to_vec(&encoded)
        .map_err(|e| e.to_string())?
        .len()
        > session::MAX_REPLY - 4096
    {
        return Err(
            "This result is too large for one editor request. Try a smaller selection.".into(),
        );
    }
    Ok(Reply::Value(encoded))
}

fn decode<T: serde::de::DeserializeOwned>(value: serde_json::Value) -> Result<T, String> {
    serde_json::from_value(value).map_err(|e| e.to_string())
}

impl Tables {
    fn request(&mut self, mut request: Incoming) -> Result<Reply, String> {
        let handle = request.handle.ok_or("Missing document handle")?;
        if request.method == method::INPUT_PART {
            let part: editors::transfer::Part = decode(request.params)?;
            if part.total > editors::MAX_CELL * 6 + 4096 || !self.documents.contains_key(&handle) {
                return Err("Invalid cell submission".into());
            }
            if part.offset == 0 {
                self.uploads.remove(&handle);
            }
            let mut receiver = self.uploads.remove(&handle).unwrap_or_default();
            let Some(json) = receiver.push(part)? else {
                self.uploads.insert(handle, receiver);
                return Ok(Reply::Value(serde_json::Value::Null));
            };
            request.params = serde_json::from_str(&json).map_err(|e| e.to_string())?;
            request.method = method::INPUT.into();
        }
        if request.method == method::CHUNK {
            let offset = decode(request.params)?;
            let json = self.pending.get(&handle).ok_or("Missing editor transfer")?;
            let part = editors::transfer::part(json, offset)?;
            if offset + part.chunk.len() == part.total {
                self.pending.remove(&handle);
            }
            return reply(&part);
        }
        if matches!(request.method.as_str(), method::CELL_TEXT | method::INPUT) {
            self.pending.remove(&handle);
        }
        if request.method == method::OPEN {
            let open: OpenParams = decode(request.params)?;
            let path = Path::new(&open.path);
            if open.editor == "workbook" {
                let book = workbook::Book::open(path, open.recovery, open.full_cells)?;
                let layout = book.layout();
                self.documents
                    .insert(handle, Document::Workbook(Box::new(book)));
                return reply(&layout);
            }
            let mut grid = Grid::new(path)?;
            if !open.full_cells {
                grid.cell_source = grid::CellSource::Preview;
            }
            let layout = grid.layout();
            self.documents.insert(handle, Document::Table(grid));
            return reply(&layout);
        }
        let grid = match self.documents.get_mut(&handle).ok_or("Unknown document")? {
            Document::Table(grid) => grid,
            Document::Workbook(book) => return book.request(request),
        };
        match request.method.as_str() {
            method::TEXT => reply(&grid.update(decode(request.params)?)?),
            method::ROWS => reply(&grid.rows(decode(request.params)?)),
            method::VIEW => reply(&grid.capture(decode(request.params)?)?),
            method::RESUME => reply(&grid.resume(&decode::<String>(request.params)?)?),
            method::CELL_TEXT => cell_reply(
                &grid.cell_text(decode(request.params)?)?,
                handle,
                &mut self.pending,
            ),
            method::INPUT => transfer(
                &grid.input(decode(request.params)?)?,
                handle,
                &mut self.pending,
            ),
            _ => Err("Unsupported editor method".into()),
        }
    }
}

impl Service for Tables {
    fn call(&mut self, _: &mut Context<'_>, request: Incoming) -> Reply {
        self.request(request).unwrap_or_else(Reply::Error)
    }

    fn release(&mut self, handle: Handle) {
        self.documents.remove(&handle);
        self.uploads.remove(&handle);
        self.pending.remove(&handle);
    }
}

fn cell_reply(
    value: &str,
    handle: Handle,
    pending: &mut HashMap<Handle, String>,
) -> Result<Reply, String> {
    if value.len() > editors::MAX_CELL {
        return Err("Cell exceeds 1 MiB".into());
    }
    transfer(&value, handle, pending)
}

fn transfer(
    value: &impl serde::Serialize,
    handle: Handle,
    pending: &mut HashMap<Handle, String>,
) -> Result<Reply, String> {
    let json = serde_json::to_string(value).map_err(|e| e.to_string())?;
    if json.len() <= session::MAX_REPLY - 4096 {
        return serde_json::from_str(&json)
            .map(Reply::Value)
            .map_err(|e| e.to_string());
    }
    let first = editors::transfer::part(&json, 0)?;
    pending.insert(handle, json);
    reply(&first)
}

fn main() -> std::io::Result<()> {
    session::serve(&[editors::CAPABILITY], Tables::default())
}

#[cfg(test)]
mod tests;
