//! An edit needs the actual byte cursor, including the half-byte and selection.
//! Navigation, searches and reload commands are never replayed.
use std::path::Path;

use crate::hex::{FileSource, HexCursor, HexPane};
use creso_extension_api::editors::{Input, RecoveryAction, RestoreParams, RestoreStep};

use crate::doc::HexDoc;

pub(crate) fn record(cursor: HexCursor, insert: bool) -> RecoveryAction {
    RecoveryAction::Record {
        context: serde_json::json!([
            cursor.offset,
            cursor.anchor,
            cursor.pane == HexPane::Text,
            cursor.low_nibble,
            insert
        ]),
    }
}

impl HexDoc {
    pub(crate) fn restore(&mut self, batch: RestoreParams) -> Result<(), String> {
        for step in batch.steps {
            match step {
                RestoreStep::Saved {
                    path: Some(path), ..
                } => {
                    let source = FileSource::open(Path::new(&path)).map_err(|e| e.to_string())?;
                    if !self.buffer.mark_saved(source) {
                        return Err("Saved length changed during recovery.".into());
                    }
                }
                RestoreStep::Saved { path: None, .. } => self.buffer.note_save_boundary(),
                RestoreStep::Edit {
                    params, context, ..
                } => {
                    match &params.input {
                        Input::Text { .. }
                        | Input::Paste { .. }
                        | Input::Undo
                        | Input::Redo
                        | Input::Cut => {}
                        Input::Key { key, .. }
                            if matches!(key.as_str(), "delete" | "backspace") => {}
                        _ => return Err("Unknown byte edit.".into()),
                    }
                    let (offset, anchor, text, low_nibble, insert): (
                        u64,
                        Option<u64>,
                        bool,
                        bool,
                        bool,
                    ) = serde_json::from_value(context).map_err(|e| e.to_string())?;
                    if offset > self.len() || anchor.is_some_and(|a| a > self.len()) {
                        return Err("Invalid recovery offset.".into());
                    }
                    self.cursor = HexCursor {
                        offset,
                        anchor,
                        pane: if text { HexPane::Text } else { HexPane::Hex },
                        low_nibble,
                    };
                    self.insert = insert;
                    let before = self.buffer.revision();
                    self.input(params);
                    if self.buffer.revision() == before {
                        return Err("Could not restore a byte edit.".into());
                    }
                }
                _ => return Err("Unknown recovery step.".into()),
            }
        }
        Ok(())
    }
}
