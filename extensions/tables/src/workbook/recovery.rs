//! Restore each edit with the sheet and filtered viewport it originally addressed.
//! The regular workbook checks still apply. No saving or clipboard writes here.
use super::Book;
use creso_extension_api::editors::{
    Effect, Input, InputParams, RecoveryAction, RestoreParams, RestoreStep,
};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
struct Position {
    sheet: usize,
    first: u32,
    min_rows: u32,
    min_cols: u32,
    query: String,
}

fn edits(input: &Input) -> bool {
    match input {
        Input::Paste { .. } | Input::Undo | Input::Redo | Input::Cut => true,
        Input::Key { key, .. } => matches!(key.as_str(), "delete" | "backspace"),
        Input::Submit { id, .. } => id == "edit",
        Input::Command { id, .. } => matches!(
            id.as_str(),
            "bold" | "italic" | "underline" | "row" | "asc" | "desc"
        ),
        _ => false,
    }
}

impl Book {
    pub(super) fn record_input(&mut self, params: InputParams) -> Result<Effect, String> {
        if !edits(&params.input) {
            return self.input(params);
        }
        let position = Position {
            sheet: self.active,
            first: self.view.first,
            min_rows: self.view.min_rows,
            min_cols: self.view.min_cols,
            query: self.view.query.clone(),
        };
        let before = self.session.history_position();
        let mut effect = self.input(params)?;
        if self.session.history_position() != before {
            effect.recovery = Some(RecoveryAction::Record {
                context: serde_json::to_value(position).map_err(|e| e.to_string())?,
            });
        }
        Ok(effect)
    }

    pub(super) fn restore(&mut self, batch: RestoreParams) -> Result<(), String> {
        for step in batch.steps {
            match step {
                RestoreStep::Saved { path, .. } => {
                    self.session.note_save_boundary(path.map(Into::into));
                }
                RestoreStep::Edit {
                    params, context, ..
                } => {
                    if !edits(&params.input) {
                        return Err("Unknown workbook edit.".into());
                    }
                    let position: Position = crate::decode(context)?;
                    self.activate(position.sheet)?;
                    self.view.first = position.first;
                    self.view.min_rows = position.min_rows;
                    self.view.min_cols = position.min_cols;
                    self.view.query = position.query;
                    self.refresh();
                    let before = self.session.history_position();
                    self.input(params)?;
                    if before == self.session.history_position() {
                        return Err("Could not restore a workbook edit.".into());
                    }
                }
                _ => return Err("Unknown recovery step.".into()),
            }
        }
        Ok(())
    }
}
