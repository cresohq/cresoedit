//! The signals that end the program.

use std::io;
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};
use std::thread;

/// Calls `heard` once when the program is asked to end. Without signals nothing is called.
pub(crate) fn listen(heard: impl FnOnce() + Send + 'static) -> io::Result<()> {
    let Ok(mut signals) = Signals::new() else {
        return Ok(());
    };
    thread::Builder::new()
        .name(String::from("creso-cli-signals"))
        .spawn(move || {
            let waker = Waker::from(Arc::new(ThreadUnparker(thread::current())));
            let mut cx = Context::from_waker(&waker);
            loop {
                match signals.poll(&mut cx) {
                    Poll::Ready(true) => {
                        heard();
                        break;
                    }
                    Poll::Ready(false) => break,
                    Poll::Pending => thread::park(),
                }
            }
        })
        .map(drop)
}

#[cfg(unix)]
struct Signals(async_signal::Signals);

#[cfg(unix)]
impl Signals {
    fn new() -> io::Result<Self> {
        use async_signal::Signal;
        async_signal::Signals::new([Signal::Term, Signal::Int, Signal::Hup]).map(Self)
    }

    /// Whether one was heard; `false` when none will be.
    fn poll(&mut self, cx: &mut Context<'_>) -> Poll<bool> {
        use futures_util::StreamExt as _;
        let next = self.0.poll_next_unpin(cx);
        next.map(|signal| signal.is_some_and(|signal| signal.is_ok()))
    }
}

/// Ctrl+C and Ctrl+Break, the closed window, and the end of the user's session. After the last
/// three, Windows gives the program a few seconds for what is still to be sent.
#[cfg(windows)]
struct Signals {
    ctrl_c: tokio::signal::windows::CtrlC,
    ctrl_break: tokio::signal::windows::CtrlBreak,
    close: tokio::signal::windows::CtrlClose,
    logoff: tokio::signal::windows::CtrlLogoff,
    shutdown: tokio::signal::windows::CtrlShutdown,
}

#[cfg(windows)]
impl Signals {
    fn new() -> io::Result<Self> {
        use tokio::signal::windows;
        Ok(Self {
            ctrl_c: windows::ctrl_c()?,
            ctrl_break: windows::ctrl_break()?,
            close: windows::ctrl_close()?,
            logoff: windows::ctrl_logoff()?,
            shutdown: windows::ctrl_shutdown()?,
        })
    }

    /// Whether one was heard; `false` when none will be.
    fn poll(&mut self, cx: &mut Context<'_>) -> Poll<bool> {
        for next in [
            self.ctrl_c.poll_recv(cx),
            self.ctrl_break.poll_recv(cx),
            self.close.poll_recv(cx),
            self.logoff.poll_recv(cx),
            self.shutdown.poll_recv(cx),
        ] {
            if let Poll::Ready(signal) = next {
                return Poll::Ready(signal.is_some());
            }
        }
        Poll::Pending
    }
}

struct ThreadUnparker(thread::Thread);

impl Wake for ThreadUnparker {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.0.unpark();
    }
}
