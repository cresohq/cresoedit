//! Blocking editor exchanges, serialized by the document lock.
use super::{
    Cell, Effect, ExtensionError, FILE_DEADLINE, MAX_CELL, OpenDocument, Selection, invalid, method,
};
use creso_extension_api::editors::transfer::{Part, Receiver};
use serde::de::DeserializeOwned;
use std::{sync::PoisonError, time::Duration};

impl OpenDocument {
    pub(super) fn input_reply(
        &self,
        params: &super::InputParams,
        deadline: Duration,
    ) -> Result<Effect, ExtensionError> {
        // A 1 MiB string of control characters can occupy 6 MiB on the wire.
        if let super::Input::Submit { text, .. } = &params.input
            && text.len() > MAX_CELL / 2
            && text.len() <= MAX_CELL
        {
            let json = serde_json::to_string(params)?;
            if json.len() > creso_extension_api::session::MAX_LINE - 4096 {
                let mut offset = 0;
                loop {
                    let part = creso_extension_api::editors::transfer::part(&json, offset)
                        .map_err(invalid)?;
                    offset += part.chunk.len();
                    if offset == json.len() {
                        return self.read_reply(method::INPUT_PART, &part, deadline);
                    }
                    self.request::<()>(method::INPUT_PART, &part, deadline)?;
                }
            }
        }
        self.read_reply(method::INPUT, params, deadline)
    }
    pub(super) fn read_reply<T: DeserializeOwned>(
        &self,
        name: &str,
        params: &impl serde::Serialize,
        deadline: Duration,
    ) -> Result<T, ExtensionError> {
        let mut value: serde_json::Value = self.request(name, params, deadline)?;
        if value.get("chunk").is_none() {
            return Ok(serde_json::from_value(value)?);
        }
        let mut receiver = Receiver::default();
        let start = std::time::Instant::now();
        loop {
            let part: Part = serde_json::from_value(value)?;
            if name == method::CELL_TEXT && part.total > MAX_CELL * 6 + 2 {
                return Err(invalid("Cell too large"));
            }
            if let Some(json) = receiver.push(part).map_err(invalid)? {
                return Ok(serde_json::from_str(&json)?);
            }
            let remaining = deadline
                .checked_sub(start.elapsed())
                .ok_or_else(|| invalid("Editor transfer timed out"))?;
            value = self.request(method::CHUNK, &receiver.offset(), remaining)?;
        }
    }

    /// Fetch the unabridged value on opening a cell.
    /// # Errors
    /// Fails for a session error or oversized reply.
    pub fn cell_text(&self, cell: Cell) -> Result<String, ExtensionError> {
        let _turn = self.busy.lock().unwrap_or_else(PoisonError::into_inner);
        let text: String = self.read_reply(method::CELL_TEXT, &cell, FILE_DEADLINE)?;
        if text.len() > MAX_CELL {
            return Err(invalid("Cell exceeds 1 MiB"));
        }
        Ok(text)
    }

    /// Save a bounded opaque view token.
    /// # Errors
    /// Fails if the editor cannot describe its view.
    pub fn capture_view(&self, selection: Selection, top: u64) -> Result<String, ExtensionError> {
        let _turn = self.busy.lock().unwrap_or_else(PoisonError::into_inner);
        let token: String = self.request(method::VIEW, &(selection, top), FILE_DEADLINE)?;
        if token.len() > 65536 {
            return Err(invalid("View state too large"));
        }
        Ok(token)
    }

    /// Restore the view after initial text synchronization.
    /// # Errors
    /// Rejects invalid layouts and any attempt to edit.
    pub fn resume_view(&self, token: &str) -> Result<(Effect, u64), ExtensionError> {
        let _turn = self.busy.lock().unwrap_or_else(PoisonError::into_inner);
        let (effect, top): (Effect, u64) = self.request(method::RESUME, &token, FILE_DEADLINE)?;
        self.check_effect(&effect)?;
        if effect.transaction.is_some() || effect.clipboard.is_some() {
            return Err(invalid("Invalid resume effect"));
        }
        Ok((effect, top))
    }
}
