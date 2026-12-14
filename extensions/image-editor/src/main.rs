//! Image Editor: a canvas editor (`surface = "canvas"`) for PNG and JPEG files.
//!
//! - CresoEdit scrolls and zooms; the extension draws the tiles it is asked for from the
//!   current pixels.
//! - Crop, rotate, flip, Resize & Compress and annotations are edits in a history with undo and
//!   redo. The crop rectangle and the shape being drawn are overlays, so dragging draws no tile.
//! - Resize & Compress asks through a native form, the stroke color through a pick list; their
//!   answers come back as input on the document.
//! - Save writes the file in place, Save As writes a copy in the same format; both keep the
//!   color profile and give the file normal permissions.
//! - With recovery on, every edit is recorded with its own description, so unsaved edits
//!   survive a restart of the extension.

mod annotation;
mod crop;
mod dialogs;
mod doc;
mod edit;
mod input;
mod overlays;
mod raster;
mod recovery;
mod save;
mod tile;
mod types;

use std::collections::HashMap;
use std::path::Path;

use creso_extension_api::editors::{
    self, OpenParams, SaveParams, Tile, TileFormat, TileParams, method,
};
use creso_extension_api::session::{self, Context, Handle, Incoming, Reply, Service};
use serde::Serialize;

use crate::doc::ImageDoc;

#[derive(Default)]
struct ImageEditor {
    files: HashMap<Handle, ImageDoc>,
}

fn reply(value: &impl Serialize) -> Reply {
    serde_json::to_value(value).map_or_else(|error| Reply::Error(error.to_string()), Reply::Value)
}

fn params<T: serde::de::DeserializeOwned>(request: &Incoming) -> Result<T, Reply> {
    serde_json::from_value(request.params.clone()).map_err(|error| Reply::Error(error.to_string()))
}

fn failed(error: &impl ToString) -> Reply {
    Reply::Error(error.to_string())
}

impl ImageEditor {
    fn handle(
        &mut self,
        context: &mut Context<'_>,
        handle: Handle,
        request: &Incoming,
    ) -> Result<Reply, Reply> {
        if request.method == method::OPEN {
            let open: OpenParams = params(request)?;
            let mut file = ImageDoc::open(Path::new(&open.path)).map_err(|error| failed(&error))?;
            file.recovery = open.recovery;
            let layout = file.layout();
            self.files.insert(handle, file);
            return Ok(reply(&layout));
        }
        let file = self
            .files
            .get_mut(&handle)
            .ok_or_else(|| Reply::Error("This file is not open".into()))?;
        match request.method.as_str() {
            method::TILE => {
                let tile: TileParams = params(request)?;
                let bytes = tile::render(file.pixels(), &tile)
                    .ok_or_else(|| Reply::Error("Invalid tile".into()))?;
                std::fs::write(&tile.path, bytes).map_err(|error| failed(&error))?;
                Ok(reply(&Tile {
                    format: TileFormat::Rgba,
                }))
            }
            method::INPUT => {
                let outcome = file.input(params(request)?);
                if let Some(dialog) = outcome.dialog {
                    context
                        .show_for(handle, dialog)
                        .map_err(|error| failed(&error))?;
                }
                Ok(reply(&outcome.effect))
            }
            method::RESTORE if file.recovery => {
                file.restore(params(request)?).map_err(Reply::Error)?;
                Ok(reply(&file.layout()))
            }
            method::SAVE => {
                let target: SaveParams = params(request)?;
                let effect = file
                    .save(target.path.as_deref())
                    .map_err(|error| failed(&error))?;
                Ok(reply(&effect))
            }
            method::RELOAD => {
                file.reload().map_err(|error| failed(&error))?;
                Ok(reply(&file.layout()))
            }
            other => Err(Reply::Error(format!("Unknown method {other}"))),
        }
    }
}

impl Service for ImageEditor {
    fn call(&mut self, context: &mut Context<'_>, request: Incoming) -> Reply {
        let Some(handle) = request.handle else {
            return Reply::Error("Expected a document handle".into());
        };
        self.handle(context, handle, &request)
            .unwrap_or_else(|error| error)
    }

    fn release(&mut self, handle: Handle) {
        self.files.remove(&handle);
    }
}

fn main() -> std::io::Result<()> {
    session::serve(&[editors::CAPABILITY], ImageEditor::default())
}
