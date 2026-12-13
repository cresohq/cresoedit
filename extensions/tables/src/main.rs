//! Shared text tables and file-backed Excel workbooks.
mod edit;
mod grid;
mod table;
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
    documents: HashMap<Handle, Document>,
}

fn reply(value: &impl serde::Serialize) -> Result<Reply, String> {
    let encoded = serde_json::to_value(value).map_err(|e| e.to_string())?;
    if serde_json::to_vec(&encoded)
        .map_err(|e| e.to_string())?
        .len()
        > session::MAX_LINE - 4096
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
    fn request(&mut self, request: Incoming) -> Result<Reply, String> {
        let handle = request.handle.ok_or("Missing document handle")?;
        if request.method == method::OPEN {
            let open: OpenParams = decode(request.params)?;
            let path = Path::new(&open.path);
            if open.editor == "workbook" {
                let book = workbook::Book::open(path, open.recovery)?;
                let layout = book.layout();
                self.documents
                    .insert(handle, Document::Workbook(Box::new(book)));
                return reply(&layout);
            }
            let grid = Grid::new(path)?;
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
            method::INPUT => reply(&grid.input(decode(request.params)?)?),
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
    }
}

fn main() -> std::io::Result<()> {
    session::serve(&[editors::CAPABILITY], Tables::default())
}

#[cfg(test)]
mod tests;
