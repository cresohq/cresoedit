//! Keeps sessions for a while after a command, so the next command or the answer to a dialog
//! finds the state again, also when the extension list reloads in between.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use super::{Session, SessionKey};

/// Owns sessions until their time is up. A sleeping thread exists only while one is held.
#[derive(Debug, Default)]
pub(super) struct Linger(Mutex<State>);

#[derive(Debug, Default)]
struct State {
    held: HashMap<SessionKey, Held>,
    /// Whether a thread waits for the next deadline.
    waiting: bool,
}

#[derive(Debug)]
struct Held {
    session: Arc<Session>,
    until: Instant,
}

impl Linger {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Holds `session` for `time` from now on.
    pub(super) fn keep(self: &Arc<Self>, key: &SessionKey, session: Arc<Session>, time: Duration) {
        let held = Held {
            session,
            until: Instant::now() + time,
        };
        let (replaced, waiting) = {
            let mut state = self.state();
            let replaced = state.held.insert(key.clone(), held);
            (replaced, std::mem::replace(&mut state.waiting, true))
        };
        // Sessions are dropped outside the lock.
        drop(replaced);
        if waiting {
            return;
        }
        let linger = Arc::downgrade(self);
        let spawned = std::thread::Builder::new()
            .name("creso-session-linger".into())
            .spawn(move || {
                while let Some(wait) = linger.upgrade().and_then(|linger| linger.expire()) {
                    std::thread::sleep(wait);
                }
            });
        if spawned.is_err() {
            let released = std::mem::take(&mut *self.state());
            drop(released);
        }
    }

    /// Lets go of the sessions whose key `matches`.
    pub(super) fn release(&self, matches: impl Fn(&SessionKey) -> bool) {
        let released: Vec<Held> = {
            let mut state = self.state();
            state
                .held
                .extract_if(|key, _| matches(key))
                .map(|(_, held)| held)
                .collect()
        };
        drop(released);
    }

    /// Lets go of the sessions whose time has come or that ended. Time until the next one, or
    /// `None` when nothing is held any more.
    fn expire(&self) -> Option<Duration> {
        let now = Instant::now();
        let (expired, next) = {
            let mut state = self.state();
            let expired: Vec<Held> = state
                .held
                .extract_if(|_, held| held.until <= now || !held.session.is_running())
                .map(|(_, held)| held)
                .collect();
            let next = state.held.values().map(|held| held.until).min();
            state.waiting = next.is_some();
            (expired, next)
        };
        drop(expired);
        next.map(|until| until.saturating_duration_since(now))
    }
}
