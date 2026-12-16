//! Connects agent turn activity to the project's local history.

use std::path::Path;

use creso_ui_agents::agent_registry::TurnActivity;
use gpui_kit::App;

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
