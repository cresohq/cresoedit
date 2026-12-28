//! Connects agent turn activity to the project's local history.

use std::path::Path;

use creso_history::ChatFileChange;
use creso_kit::{App, Task};
use creso_ui_agents::agent_registry::TurnActivity;
use tracing::warn;

use super::LocalHistory;

pub(crate) fn record_turn_activity(activity: TurnActivity, cwd: &Path, cx: &mut App) {
    if !LocalHistory::enabled(cx) {
        return;
    }
    let store = LocalHistory::store(cwd, cx);
    cx.background_executor()
        .spawn(async move { activity.record(&store) })
        .detach();
}

/// Files the turns of `chat_id` changed, read in the background. Empty when Local History is off.
pub(crate) fn chat_file_changes(
    cwd: &Path,
    chat_id: &str,
    cx: &mut App,
) -> Task<Vec<ChatFileChange>> {
    if !LocalHistory::enabled(cx) {
        return Task::ready(Vec::new());
    }
    let store = LocalHistory::store(cwd, cx);
    let chat_id = chat_id.to_owned();
    cx.background_executor().spawn(async move {
        store.chat_changes(&chat_id).unwrap_or_else(|err| {
            warn!(
                ?err,
                "Local history could not list the files a chat changed"
            );
            Vec::new()
        })
    })
}
