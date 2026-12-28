//! `SIGTERM` and `SIGINT` (a plain `kill`, a logout, Ctrl+C in the terminal) quit the app like
//! the Quit command: the session is saved, unsaved tabs are backed up, and the SSH masters of
//! remote projects end instead of being left running.

use async_signal::{Signal, Signals};
use creso_kit::App;
use futures_util::StreamExt as _;
use tracing::{info, warn};

/// Starts listening for termination signals. The first one quits after running saves finish;
/// a second one quits without waiting for them.
///
/// Only for the real app: tests and the render-count harness keep the default signal handling.
pub(crate) fn quit_on_termination_signals(cx: &App) {
    let mut signals = match Signals::new([Signal::Term, Signal::Int]) {
        Ok(signals) => signals,
        Err(err) => {
            warn!(?err, "Could not listen for termination signals");
            return;
        }
    };
    cx.spawn(async move |cx| {
        let mut received = 0_u32;
        while let Some(signal) = signals.next().await {
            let signal = match signal {
                Ok(signal) => signal,
                Err(err) => {
                    warn!(?err, "Stopped listening for termination signals");
                    break;
                }
            };
            received += 1;
            info!(?signal, "Quitting on termination signal");
            if received == 1 {
                cx.update(|cx| super::quit::quit_after_saves(false, cx));
            } else {
                cx.update(|cx| cx.quit());
            }
        }
    })
    .detach();
}
