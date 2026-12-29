//! Quitting without losing work: running saves finish and the unsaved tabs of every window are
//! backed up before the app exits; they come back on the next start. Only tabs no backup covers
//! (viewer edits such as a PDF's, extension documents) are asked about, one window at a time.
//! Then one dialog says that the agents that work go on.

mod phase;

use std::time::Duration;

use creso_kit::{App, AppContext as _, AsyncApp, BorrowAppContext, Task};

use super::{AppState, OpenWindow, open_windows};
use crate::unsaved_backups::UnsavedBackups;
use crate::workspace::LeaveReason;
use crate::workspace::leaving_agents::{self, agents_need_question};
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
                let confirmed = confirm_all_windows(cx).await && confirm_agents(cx).await;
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
    for OpenWindow { handle, workspace } in open_windows(cx) {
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
    for target in cx.update(|cx| open_windows(cx)) {
        let decision = cx.update(|cx| ask_window(&target, cx));
        if let Some(decision) = decision
            && !decision.await
        {
            return false;
        }
    }
    true
}

/// Says in the front window that the agents go on, once per quit. `false`: the user cancelled.
#[expect(
    clippy::future_not_send,
    reason = "runs on GPUI's single-threaded foreground executor via cx.spawn"
)]
async fn confirm_agents(cx: &AsyncApp) -> bool {
    let decision = cx.update(|cx| {
        if !agents_need_question(cx) {
            return None;
        }
        let windows = open_windows(cx);
        let active = cx.active_window().map(|window| window.window_id());
        let front = |window: &&OpenWindow| Some(window.handle.window_id()) == active;
        let target = windows.iter().find(front).or_else(|| windows.first())?;
        target.update(cx, leaving_agents::confirm)
    });
    match decision {
        Some(decision) => decision.await,
        None => true,
    }
}

/// Whether the app quits once the window that is asked to close is gone, while agents work that
/// the user should hear about.
pub(crate) fn closing_leaves_agents(cx: &App) -> bool {
    let is_last = !cfg!(target_os = "macos")
        && cx
            .try_global::<AppState>()
            .is_some_and(|state| state.windows.len() <= 1);
    is_last && agents_need_question(cx)
}

/// Opens the dialog in `target` when it has tabs no backup covers, bringing the window forward.
fn ask_window(target: &OpenWindow, cx: &mut App) -> Option<Task<bool>> {
    target.update(cx, |ws, window, cx| {
        let ids = ws.tabs_needing_save_decision(cx);
        if ids.is_empty() {
            return None;
        }
        window.activate_window();
        Some(ws.confirm_leaving_unsaved(LeaveReason::Quit, ids, window, cx))
    })?
}

fn saves_running(cx: &mut App) -> bool {
    open_windows(cx).iter().any(|window| {
        window
            .workspace
            .upgrade()
            .is_some_and(|entity| entity.read(cx).has_running_saves())
    })
}

/// Hands the latest unsaved text of every window to the backup writer.
pub(super) fn back_up_all_windows(cx: &mut App) {
    for window in open_windows(cx) {
        if let Some(entity) = window.workspace.upgrade() {
            entity.update(cx, |ws, cx| ws.back_up_unsaved(true, cx));
        }
    }
}
