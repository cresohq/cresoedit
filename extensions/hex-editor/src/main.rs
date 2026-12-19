//! Hex Editor: a custom editor (`ui.editors`) that shows any file as rows of 16 bytes in hex
//! and as characters.
//!
//! - Only the rows CresoEdit asks for are read; edits live in a piece list
//!   (`crate::hex`), so files of any size open at once and saving copies untouched bytes.
//! - Type hex digits in the hex pane or text in the character pane (Tab switches). Insert
//!   toggles between inserting and overwriting; Backspace and Delete remove bytes.
//! - Find searches hex bytes or text, Go to Offset jumps to a decimal or `0x` offset.
//! - Saving writes a temporary file and puts it in place. When another program changed the file
//!   since it was opened, a second save can replace it only if the original is still readable.

mod doc;
mod edit;
mod find;
mod hex;
mod recovery;

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::hex::{HexBuffer, HexError, HexSaveTarget};
use creso_extension_api::editors::{
    self, Effect, OpenParams, Rows, RowsParams, SaveParams, method,
};
use creso_extension_api::session::{self, Context, Handle, Incoming, Reply, Service};
use serde::Serialize;

use crate::doc::HexDoc;

#[derive(Default)]
struct HexEditor {
    files: HashMap<Handle, HexDoc>,
}

/// Encodes the answer directly: a page of rows is thousands of cells, and building a JSON tree
/// first would cost several times as much.
fn reply(value: &impl Serialize) -> Reply {
    Reply::encode(value)
}

fn params<T: serde::de::DeserializeOwned>(request: &Incoming) -> Result<T, Reply> {
    serde_json::from_value(request.params.clone()).map_err(|error| Reply::Error(error.to_string()))
}

fn failed(error: &HexError) -> Reply {
    Reply::Error(error.to_string())
}

/// Saves `file` to `path` (its own file when they are the same).
fn save(file: &mut HexDoc, path: Option<&str>) -> Result<Effect, Reply> {
    let origin = file.buffer.source().clone();
    let target = match path.map(PathBuf::from) {
        Some(path) if !same_file(&path, origin.path()) => HexSaveTarget::SaveAs(path),
        _ if !file.buffer.is_dirty() => {
            return Ok(Effect {
                dirty: Some(false),
                ..Effect::default()
            });
        }
        _ if !origin.is_intact().map_err(|error| failed(&error))? => {
            file.overwrite_next = None;
            return Err(Reply::Error(
                "Reload required. The file changed in place and the original bytes are unavailable.".into(),
            ));
        }
        _ => HexSaveTarget::InPlace {
            overwrite: file.overwrite_next.take().is_some_and(|stamp| {
                crate::hex::FileSource::open(origin.path())
                    .is_ok_and(|current| current.stamp() == stamp)
            }),
        },
    };
    let saved = match crate::hex::save(&file.buffer.snapshot(), &origin, &target) {
        Ok(saved) => saved,
        Err(HexError::Conflict) => {
            file.overwrite_next = Some(
                crate::hex::FileSource::open(origin.path())
                    .map_err(|error| failed(&error))?
                    .stamp(),
            );
            return Err(Reply::Error(
                "The file changed on disk since it was opened. Save again to replace it".into(),
            ));
        }
        Err(error) => return Err(failed(&error)),
    };
    file.overwrite_next = None;
    file.confirm_reload = false;
    if !file.buffer.mark_saved(saved.source.clone()) {
        // Another program changed the file right after it was written: show it as it is now.
        file.replace_buffer(HexBuffer::from_source(saved.source));
    }
    Ok(Effect {
        layout: Some(file.layout()),
        dirty: Some(file.buffer.is_dirty()),
        ..Effect::default()
    })
}

/// Whether `a` and `b` name the same file (as given, or after resolving links).
fn same_file(a: &Path, b: &Path) -> bool {
    a == b
        || matches!(
            (std::fs::canonicalize(a), std::fs::canonicalize(b)),
            (Ok(a), Ok(b)) if a == b
        )
}

impl HexEditor {
    fn open(&mut self, handle: Handle, request: &Incoming) -> Result<Reply, Reply> {
        let open: OpenParams = params(request)?;
        let mut file = HexDoc::open(Path::new(&open.path)).map_err(|error| failed(&error))?;
        file.recovery = open.recovery;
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
                let count = range
                    .count
                    .min(u32::try_from(editors::MAX_ROWS).unwrap_or(u32::MAX));
                let rows = file
                    .rows(range.start, count)
                    .map_err(|error| failed(&error))?;
                Ok(reply(&Rows { rows }))
            }
            method::INPUT => Ok(reply(&file.input(params(request)?))),
            method::RESTORE if file.recovery => {
                file.restore(params(request)?).map_err(Reply::Error)?;
                Ok(reply(&file.layout()))
            }
            method::SAVE => {
                let target: SaveParams = params(request)?;
                Ok(reply(&save(file, target.path.as_deref())?))
            }
            method::RELOAD => {
                let path = file.buffer.source().path().to_path_buf();
                let buffer = HexBuffer::open(&path).map_err(|error| failed(&error))?;
                file.replace_buffer(buffer);
                Ok(reply(&file.layout()))
            }
            other => Err(Reply::Error(format!("Unknown method {other}"))),
        }
    }
}

impl Service for HexEditor {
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
    session::serve(&[editors::CAPABILITY], HexEditor::default())
}

#[cfg(test)]
mod tests;
