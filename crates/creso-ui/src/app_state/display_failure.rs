//! The windows cannot be shown any more: unsaved text is backed up at once and the user is told
//! outside the windows, by a desktop notification and, when the app has to close, a notice at the
//! next start.

use creso_kit::{App, DisplayFailure, SystemNotification};
use tracing::error;

use super::quit::{back_up_all_windows, quit_in_progress};
use crate::unsaved_backups::UnsavedBackups;

const TAG: &str = "display-failure";

/// Reacts to display failures for as long as the app runs. Costs nothing until one happens.
pub(super) fn watch(cx: &App) {
    cx.on_display_failure(|failure, cx| {
        error!(reason = failure.reason(), "The windows cannot be shown");
        back_up_all_windows(cx);
        // During a quit (a logout, for example) nobody misses the windows.
        let expected = quit_in_progress(cx);
        if !expected {
            cx.show_system_notification(notification(&failure));
        }
        if let DisplayFailure::Disconnected(reason) = failure {
            finish_before_exit((!expected).then_some(reason), cx);
        }
    });
}

/// Waits until the backups and, with a `reason`, the note for the next start are written: the app
/// ends right after this, and there is no window left that the wait could freeze.
fn finish_before_exit(reason: Option<String>, cx: &App) {
    let (done, noted) = async_channel::bounded::<()>(1);
    cx.background_executor()
        .spawn(async move {
            if let Some(reason) = reason
                && let Err(err) = creso_core::note_display_lost(&reason)
            {
                error!(?err, "Could not note the lost display for the next start");
            }
            drop(done);
        })
        .detach();
    // Both only end with a closed channel or the answer; the backups give up after a while.
    let _ = UnsavedBackups::flushed(cx).recv_blocking();
    let _ = noted.recv_blocking();
}

fn notification(failure: &DisplayFailure) -> SystemNotification {
    let (title, body) = match failure {
        DisplayFailure::Disconnected(_) => (
            tr!("workspace.display_failure.cresoedit_had_to_close"),
            tr!("workspace.display_failure.the_connection_to_the_display_ended"),
        ),
        _ => (
            tr!("workspace.display_failure.cresoedit_cannot_draw_its_windows"),
            tr!("workspace.display_failure.the_graphics_card_does_not_respond"),
        ),
    };
    SystemNotification {
        tag: TAG.into(),
        title: title.into(),
        body: body.into(),
        actions: Vec::new(),
    }
}
