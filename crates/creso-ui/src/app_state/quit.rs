//! Quitting without losing work: running saves finish and the unsaved tabs of every window are
//! backed up before the app exits; they come back on the next start. Only tabs no backup covers
//! (viewer edits such as a PDF's, extension documents) are asked about, one window at a time.

mod phase;

use std::time::Duration;

use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, AsyncApp, BorrowAppContext, Task, WeakEntity,
};

use super::AppState;
use crate::unsaved_backups::UnsavedBackups;
use crate::workspace::CresoWorkspace;
use crate::workspace::LeaveReason;
pub(crate) use phase::QuitPhase;
use phase::{QuitStart, after_asking, closes_without_asking, quit_start};

/// How often a quit checks whether the running saves are done.
const SAVE_POLL: Duration = Duration::from_millis(50);
/// How many checks a quit waits at most for running saves (10 seconds).
const MAX_SAVE_POLLS: u32 = 200;

/// The Quit command (`⌘Q`, menu): asks about tabs no backup covers, waits for running saves,
/// backs up the unsaved tabs, then quits. `ask` is `false` for a termination signal, which
/// nobody may be there to answer.
pub(super) fn quit_after_saves(ask: bool, cx: &mut App) {
    let Some(state) = cx.try_global::<AppState>() else {
        cx.quit();
        return;
    };
    match quit_start(state.quit_phase, ask) {
        QuitStart::Ignore => {}
        QuitStart::ShowDialog => show_open_dialogs(cx),
        QuitStart::Finish => {
            cx.update_global::<AppState, _>(|state, _| state.quit_phase = QuitPhase::Finishing);
            finish_quit(cx);
        }
        QuitStart::Ask => {
            cx.update_global::<AppState, _>(|state, _| state.quit_phase = QuitPhase::Asking);
            cx.spawn(async move |cx| {
                let confirmed = confirm_all_windows(cx).await;
                cx.update(|cx| {
                    let proceed = cx.update_global::<AppState, _>(|state, _| {
                        let (phase, proceed) = after_asking(state.quit_phase, confirmed);
                        state.quit_phase = phase;
                        proceed
                    });
                    if proceed {
                        finish_quit(cx);
                    }
                });
            })
            .detach();
        }
    }
}

/// Waits for running saves, backs up the unsaved tabs of every window, then quits.
fn finish_quit(cx: &App) {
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

/// Whether a closing window skips asking about its tabs: the quit was confirmed and is
/// finishing. While the quit dialogs still ask, a closing window asks for itself.
pub(crate) fn quit_in_progress(cx: &App) -> bool {
    cx.try_global::<AppState>()
        .is_some_and(|state| closes_without_asking(state.quit_phase, state.quitting))
}

/// Brings the windows whose Save or Discard dialog is open to the front.
fn show_open_dialogs(cx: &mut App) {
    let windows: Vec<(AnyWindowHandle, WeakEntity<CresoWorkspace>)> =
        cx.try_global::<AppState>().map_or_else(Vec::new, |state| {
            state
                .windows
                .iter()
                .map(|tracked| (tracked.handle, tracked.workspace.clone()))
                .collect()
        });
    for (handle, workspace) in windows {
        let asking = workspace
            .upgrade()
            .is_some_and(|entity| entity.read(cx).is_asking_to_leave());
        if asking {
            let _ = cx.update_window(handle, |_, window, _| window.activate_window());
        }
    }
}

/// Asks every window with tabs no backup covers, one after the other. `false` when one of them
/// answered Cancel or its save failed: the app stays open.
#[expect(
    clippy::future_not_send,
    reason = "runs on GPUI's single-threaded foreground executor via cx.spawn"
)]
async fn confirm_all_windows(cx: &AsyncApp) -> bool {
    let windows: Vec<(AnyWindowHandle, WeakEntity<CresoWorkspace>)> = cx.update(|cx| {
        cx.try_global::<AppState>().map_or_else(Vec::new, |state| {
            state
                .windows
                .iter()
                .map(|tracked| (tracked.handle, tracked.workspace.clone()))
                .collect()
        })
    });
    for (handle, workspace) in windows {
        let decision = cx.update(|cx| ask_window(handle, &workspace, cx));
        if let Some(decision) = decision
            && !decision.await
        {
            return false;
        }
    }
    true
}

/// Opens the dialog in `handle` when it has tabs no backup covers, bringing the window forward.
fn ask_window(
    handle: AnyWindowHandle,
    workspace: &WeakEntity<CresoWorkspace>,
    cx: &mut App,
) -> Option<Task<bool>> {
    let entity = workspace.upgrade()?;
    cx.update_window(handle, |_, window, cx| {
        entity.update(cx, |ws, cx| {
            let ids = ws.tabs_needing_save_decision(cx);
            if ids.is_empty() {
                return None;
            }
            window.activate_window();
            Some(ws.confirm_leaving_unsaved(LeaveReason::Quit, ids, window, cx))
        })
    })
    .ok()
    .flatten()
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
