//! Gives memory back to the system after work that needed a lot of it.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use creso_chats_client::protocol::{Command, ToLogic};
use tokio::runtime::Handle;

/// How long nothing big may happen before the memory goes back: what follows right away should
/// find it in place.
const REST: Duration = Duration::from_secs(2);

/// Whether whole chats are read, sent, or put away for `message`.
pub(super) const fn needs_much(message: &ToLogic) -> bool {
    matches!(
        message,
        ToLogic::Request {
            command: Command::OpenProject { .. }
                | Command::CloseProject { .. }
                | Command::ListProjects { .. }
                | Command::ReadChats { .. }
                | Command::Archive { .. }
                | Command::DeleteArchived { .. },
            ..
        }
    )
}

/// Calls `release` once after the last of several calls. Nothing runs without a call.
pub(super) struct Freed {
    release: fn(),
    rest: Duration,
    /// Counts the calls, so the waiting task notices new ones.
    asked: Cell<u64>,
    waiting: Cell<bool>,
}

impl Freed {
    pub(super) fn new(release: fn()) -> Rc<Self> {
        Self::resting(release, REST)
    }

    fn resting(release: fn(), rest: Duration) -> Rc<Self> {
        Rc::new(Self {
            release,
            rest,
            asked: Cell::new(0),
            waiting: Cell::new(false),
        })
    }

    pub(super) fn release_soon(self: &Rc<Self>, threads: &Handle) {
        self.asked.set(self.asked.get().wrapping_add(1));
        if self.waiting.replace(true) {
            return;
        }
        let (freed, threads) = (Rc::clone(self), threads.clone());
        super::thread::run_here(async move {
            loop {
                let seen = freed.asked.get();
                tokio::time::sleep(freed.rest).await;
                if freed.asked.get() == seen {
                    break;
                }
            }
            freed.waiting.set(false);
            // It can take a while, and the chats go on meanwhile.
            threads.spawn_blocking(freed.release);
        });
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use tokio::task::LocalSet;

    use super::*;

    static RELEASED: AtomicUsize = AtomicUsize::new(0);

    fn count() {
        RELEASED.fetch_add(1, Ordering::SeqCst);
    }

    #[test]
    fn memory_goes_back_once_after_the_last_of_several_calls()
    -> Result<(), Box<dyn std::error::Error>> {
        const REST: Duration = Duration::from_millis(200);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()?;
        LocalSet::new().block_on(&runtime, async {
            let freed = Freed::resting(count, REST);
            let threads = Handle::current();
            for _ in 0..5 {
                freed.release_soon(&threads);
                tokio::time::sleep(REST / 8).await;
            }
            assert_eq!(RELEASED.load(Ordering::SeqCst), 0, "too early");
            tokio::time::sleep(REST * 4).await;
            assert_eq!(RELEASED.load(Ordering::SeqCst), 1);
            freed.release_soon(&threads);
            tokio::time::sleep(REST * 4).await;
            assert_eq!(RELEASED.load(Ordering::SeqCst), 2, "a later call");
        });
        Ok(())
    }
}
