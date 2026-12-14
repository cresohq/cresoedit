//! The editor session: one [`PdfEditor`] per handle, requests dispatched by method.

use std::collections::HashMap;
use std::io::Write as _;
use std::path::Path;

use creso_extension_api::editors::{InputParams, OpenParams, SaveParams, TileParams, method};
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

fn transfer_clipboard(
    effect: &mut creso_extension_api::editors::Effect,
    path: Option<&str>,
) -> Result<(), Reply> {
    // Even a single byte can take six bytes as a JSON escape.
    if effect
        .clipboard
        .as_ref()
        .is_some_and(|text| text.len() > creso_extension_api::session::MAX_LINE / 8)
        && let Some(text) = effect.clipboard.take()
    {
        if let Some(path) = path {
            std::fs::OpenOptions::new()
                .write(true)
                .truncate(true)
                .open(path)
                .and_then(|mut file| file.write_all(text.as_bytes()))
                .map_err(|error| Reply::Error(error.to_string()))?;
        } else if serde_json::to_vec(&text)
            .is_ok_and(|bytes| bytes.len() + 1024 < creso_extension_api::session::MAX_LINE)
        {
            effect.clipboard = Some(text);
        } else {
            return Err(Reply::Error(
                "Update CresoEdit to copy this much text".into(),
            ));
        }
    }

    Ok(())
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
            method::INPUT => {
                let mut input: InputParams = params(request)?;
                let path = input.clipboard_path.take();
                let mut effect = editor.input(input);
                transfer_clipboard(&mut effect, path.as_deref())?;
                Ok(reply(&effect))
            }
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

#[cfg(test)]
mod tests {
    use creso_extension_api::editors::{Effect, MAX_CLIPBOARD};

    #[test]
    fn large_replies_use_only_existing_host_files() -> Result<(), Box<dyn std::error::Error>> {
        let file = tempfile::NamedTempFile::new()?;
        let path = file.path().to_owned();
        let mut effect = Effect {
            clipboard: Some("a".repeat(MAX_CLIPBOARD)),
            ..Effect::default()
        };
        assert!(super::transfer_clipboard(&mut effect, path.to_str()).is_ok());
        assert!(effect.clipboard.is_none());
        assert_eq!(file.as_file().metadata()?.len(), MAX_CLIPBOARD as u64);
        drop(file);
        effect.clipboard = Some("b".repeat(MAX_CLIPBOARD));
        assert!(super::transfer_clipboard(&mut effect, path.to_str()).is_err());
        assert!(!path.exists());
        Ok(())
    }
}
