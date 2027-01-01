//! The signals that end a program, such as when the computer is turned off.

#[cfg(unix)]
use std::future::poll_fn;
#[cfg(unix)]
use std::task::Poll;

#[cfg(unix)]
use tokio::signal::unix::{Signal, SignalKind, signal};
#[cfg(unix)]
use tracing::warn;

/// Lets this thread, and every thread and program it starts from now on, get all signals.
///
/// A program inherits what the thread that started it blocks. The background threads of macOS
/// block nearly everything, and the editor starts the manager from one. Its agents would then
/// never hear that a command has ended (`SIGCHLD`): Codex shows each one as still running.
#[cfg(unix)]
pub(crate) fn unblock() {
    if let Err(err) = nix::sys::signal::SigSet::empty().thread_set_mask() {
        warn!(%err, "The chat manager and its agents may miss signals");
    }
}

/// Hears them, so that everything can be saved first.
#[cfg(unix)]
pub(crate) struct AskedToEnd(Vec<Signal>);

#[cfg(unix)]
impl AskedToEnd {
    pub(crate) fn new() -> Self {
        let kinds = [SignalKind::terminate(), SignalKind::interrupt()];
        let signals = kinds.into_iter().filter_map(|kind| {
            signal(kind)
                .inspect_err(|err| warn!(%err, "The chat manager cannot save when it is ended"))
                .ok()
        });
        Self(signals.collect())
    }

    pub(crate) async fn heard(&mut self) {
        poll_fn(|cx| {
            let mut signals = self.0.iter_mut();
            if signals.any(|signal| signal.poll_recv(cx) == Poll::Ready(Some(()))) {
                Poll::Ready(())
            } else {
                Poll::Pending
            }
        })
        .await;
    }
}

/// Windows does not ask a program without a window.
#[cfg(windows)]
pub(crate) struct AskedToEnd;

#[cfg(windows)]
impl AskedToEnd {
    pub(crate) const fn new() -> Self {
        Self
    }

    #[expect(clippy::needless_pass_by_ref_mut, reason = "as on the other systems")]
    pub(crate) async fn heard(&mut self) {
        std::future::pending::<()>().await;
    }
}
