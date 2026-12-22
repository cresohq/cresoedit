//! Restoring unsaved edits after the extension restarted (an update, a refresh, a crash). Every
//! recorded edit carries the edit itself as its context, so no pointer event is replayed; undo
//! and redo carry none.

use std::path::Path;

use creso_extension_api::editors::{Input, RestoreParams, RestoreStep};

use crate::doc::{ImageDoc, Mode};
use crate::edit::Op;

impl ImageDoc {
    /// Applies `batch` to the freshly opened original.
    pub(crate) fn restore(&mut self, batch: RestoreParams) -> Result<(), String> {
        for step in batch.steps {
            match step {
                RestoreStep::Saved {
                    path: Some(path), ..
                } => {
                    self.file_bytes = std::fs::metadata(&path)
                        .map_err(|error| error.to_string())?
                        .len();
                    self.path = Path::new(&path).to_path_buf();
                    self.history.mark_saved();
                }
                // An older save, or one whose file changed since: no position matches the disk.
                RestoreStep::Saved { path: None, .. } => self.history.forget_saved(),
                RestoreStep::Edit {
                    params, context, ..
                } => {
                    let applied = match (&params.input, context.is_null()) {
                        (Input::Undo, true) => self.undo(),
                        (Input::Redo, true) => self.redo(),
                        (_, false) => {
                            let edit: Op = serde_json::from_value(context)
                                .map_err(|_| "Unknown image edit.".to_owned())?;
                            self.apply(edit).map(|()| true)
                        }
                        _ => return Err("Unknown image edit.".into()),
                    };
                    if !applied.map_err(|error| error.to_string())? {
                        return Err("Could not restore an image edit.".into());
                    }
                }
                _ => return Err("Unknown recovery step.".into()),
            }
        }
        self.mode = Mode::View;
        Ok(())
    }
}
