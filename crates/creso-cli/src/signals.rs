//! The signals that end the program.

use std::io;
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};
use std::thread;

use async_signal::{Signal, Signals};
use futures_util::StreamExt as _;

/// Calls `heard` once when the program is asked to end. Without signals nothing is called.
pub(crate) fn listen(heard: impl FnOnce() + Send + 'static) -> io::Result<()> {
    #[cfg(unix)]
    let watched = [Signal::Term, Signal::Int, Signal::Hup];
    #[cfg(not(unix))]
    let watched = [Signal::Int];

    let Ok(mut signals) = Signals::new(watched) else {
        return Ok(());
    };
    thread::Builder::new()
        .name(String::from("creso-cli-signals"))
        .spawn(move || {
            let waker = Waker::from(Arc::new(ThreadUnparker(thread::current())));
            let mut cx = Context::from_waker(&waker);
            loop {
                match signals.poll_next_unpin(&mut cx) {
                    Poll::Ready(Some(Ok(_))) => {
                        heard();
                        break;
                    }
                    Poll::Ready(Some(Err(_)) | None) => break,
                    Poll::Pending => thread::park(),
                }
            }
        })
        .map(drop)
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
