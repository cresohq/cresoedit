//! What the turns of a chat do to files, for the local history of an editor.

use std::path::PathBuf;
use std::time::SystemTime;

use creso_history::{HistoryStore, TurnRef};
use serde::{Deserialize, Serialize};
use tracing::warn;

/// A turn announced files it edits, or ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnActivity {
    pub turn: TurnRef,
    pub label: String,
    pub started: SystemTime,
    pub at: SystemTime,
    /// The files it edits.
    pub claim: Option<Vec<PathBuf>>,
    pub ended: bool,
}

impl TurnActivity {
    /// Records the activity in the supplied history store. Run on a background executor.
    pub fn record(self, store: &HistoryStore) {
        if let Some(paths) = &self.claim
            && let Err(err) =
                store.record_claim(&self.turn, &self.label, self.started, self.at, paths)
        {
            warn!(?err, "Local history could not record an agent edit");
        }
        if self.ended
            && let Err(err) = store.record_turn_end(&self.turn, self.at)
        {
            warn!(
                ?err,
                "Local history could not record the end of an agent turn"
            );
        }
    }
}
