//! Quitting without losing work: running saves finish and the unsaved tabs of every window are
//! backed up before the app exits. No dialog asks; the tabs come back on the next start.

use std::time::Duration;

use gpui_kit::{App, BorrowAppContext, WeakEntity};

use super::AppState;
use crate::unsaved_backups::UnsavedBackups;
use crate::workspace::CresoWorkspace;

/// How often a quit checks whether the running saves are done.
const SAVE_POLL: Duration = Duration::from_millis(50);
/// How many checks a quit waits at most for running saves (10 seconds).
const MAX_SAVE_POLLS: u32 = 200;

/// The Quit command (`⌘Q`, menu): waits for running saves, backs up the unsaved tabs, then quits.
pub(super) fn quit_after_saves(cx: &mut App) {
    let Some(state) = cx.try_global::<AppState>() else {
        cx.quit();
        return;
    };
    if state.quit_requested {
        return;
    }
    cx.update_global::<AppState, _>(|state, _| state.quit_requested = true);
    cx.spawn(async move |cx| {
        let mut polls = 0;
        while polls < MAX_SAVE_POLLS && cx.update(saves_running) {
            cx.background_executor().timer(SAVE_POLL).await;
            polls += 1;
        }
        let flushed = cx.update(|cx| {
            back_up_all_windows(cx);
            UnsavedBackups::flushed(cx)
        });
        let _ = flushed.recv().await;
        cx.update(|cx| cx.quit());
    })
    .detach();
}

fn workspaces(cx: &App) -> Vec<WeakEntity<CresoWorkspace>> {
    cx.try_global::<AppState>().map_or_else(Vec::new, |state| {
        state
            .windows
            .iter()
            .map(|tracked| tracked.workspace.clone())
            .collect()
    })
}

fn saves_running(cx: &mut App) -> bool {
    workspaces(cx).iter().any(|workspace| {
        workspace
            .upgrade()
            .is_some_and(|entity| entity.read(cx).has_running_saves())
    })
}

/// Hands the latest unsaved text of every window to the backup writer.
pub(super) fn back_up_all_windows(cx: &mut App) {
    for workspace in workspaces(cx) {
        if let Some(entity) = workspace.upgrade() {
            entity.update(cx, |ws, cx| ws.back_up_unsaved(true, cx));
        }
    }
}
