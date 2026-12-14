//! The editor session: one [`PdfEditor`] per handle, requests dispatched by method.

use std::collections::HashMap;
use std::path::Path;

use creso_extension_api::editors::{OpenParams, SaveParams, TileParams, method};
use creso_extension_api::session::{Context, Handle, Incoming, Reply, Service};
use serde::Serialize;

use crate::editor::PdfEditor;
use crate::pdf::Engine;

/// The PDF Viewer's editors.
pub struct PdfViewer {
    engine: Box<dyn Engine>,
    files: HashMap<Handle, PdfEditor>,
}

impl std::fmt::Debug for PdfViewer {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PdfViewer")
            .field("files", &self.files.len())
            .finish_non_exhaustive()
    }
}

fn reply(value: &impl Serialize) -> Reply {
    serde_json::to_value(value).map_or_else(|error| Reply::Error(error.to_string()), Reply::Value)
}

fn params<T: serde::de::DeserializeOwned>(request: &Incoming) -> Result<T, Reply> {
    serde_json::from_value(request.params.clone()).map_err(|error| Reply::Error(error.to_string()))
}

impl PdfViewer {
    /// A viewer that opens documents with `engine`.
    pub fn new(engine: Box<dyn Engine>) -> Self {
        Self {
            engine,
            files: HashMap::new(),
        }
    }

    fn handle(&mut self, handle: Handle, request: &Incoming) -> Result<Reply, Reply> {
        if request.method == method::OPEN {
            let open: OpenParams = params(request)?;
            let editor =
                PdfEditor::open(self.engine.as_ref(), Path::new(&open.path), open.recovery)
                    .map_err(Reply::Error)?;
            let layout = editor.layout();
            self.files.insert(handle, editor);
            return Ok(reply(&layout));
        }
        let editor = self
            .files
            .get_mut(&handle)
            .ok_or_else(|| Reply::Error("This file is not open".into()))?;
        match request.method.as_str() {
            method::TILE => {
                let tile: TileParams = params(request)?;
                let (answer, pixels) = editor.tile(&tile).map_err(Reply::Error)?;
                std::fs::write(&tile.path, pixels)
                    .map_err(|error| Reply::Error(error.to_string()))?;
                Ok(reply(&answer))
            }
            method::INPUT => Ok(reply(&editor.input(params(request)?))),
            method::SAVE => {
                let target: SaveParams = params(request)?;
                let effect = editor.save(target.path.as_deref()).map_err(Reply::Error)?;
                Ok(reply(&effect))
            }
            method::RELOAD => {
                let layout = editor.reload(self.engine.as_ref()).map_err(Reply::Error)?;
                Ok(reply(&layout))
            }
            method::RESTORE => {
                let layout = editor.restore(params(request)?).map_err(Reply::Error)?;
                Ok(reply(&layout))
            }
            other => Err(Reply::Error(format!("Unknown method {other}"))),
        }
    }
}

impl Service for PdfViewer {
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
