//! One shared session per window, extension and purpose, owned by everyone who acquired it.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::time::Duration;

use super::linger::Linger;
use super::{PromptSink, Session, SessionEnd};
use crate::ExtensionError;

/// Who owns a session and what it is for.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SessionKey {
    /// Host window that started the session.
    pub window: u64,
    /// Package id of the extension.
    pub extension_id: String,
    /// Purpose passed to the extension.
    pub purpose: String,
}

#[derive(Debug)]
enum Slot {
    /// Lives as long as at least one owner holds the `Arc`. The end reason stays readable
    /// after the session is gone.
    Live {
        session: Weak<Session>,
        outcome: Arc<OnceLock<SessionEnd>>,
    },
    /// Failed to start or stopped on its own. Stays failed until the extension is re-enabled,
    /// so a crashing extension is not started again by every caller.
    Failed,
}

#[derive(Debug, Default)]
struct Table {
    slots: HashMap<SessionKey, Slot>,
    /// Keys whose session starts right now. Other callers wait for it.
    starting: HashSet<SessionKey>,
    /// Bumped by [`SessionRegistry::stop_extension`] and [`SessionRegistry::close_window`], so a
    /// start that was running at that moment is discarded instead of stored.
    extension_epochs: HashMap<String, u64>,
    window_epochs: HashMap<u64, u64>,
}

impl Table {
    fn epoch(&self, key: &SessionKey) -> (u64, u64) {
        (
            self.extension_epochs
                .get(&key.extension_id)
                .copied()
                .unwrap_or(0),
            self.window_epochs.get(&key.window).copied().unwrap_or(0),
        )
    }

    /// Removes the matching slots and returns their sessions that are still owned.
    fn take(&mut self, matches: impl Fn(&SessionKey) -> bool) -> Vec<Arc<Session>> {
        let mut taken = Vec::new();
        self.slots.retain(|key, slot| {
            if !matches(key) {
                return true;
            }
            if let Slot::Live { session, .. } = slot
                && let Some(session) = session.upgrade()
            {
                taken.push(session);
            }
            false
        });
        taken
    }
}

/// Shares sessions between owners. The last owner to drop its `Arc<Session>` closes it.
#[derive(Debug, Default)]
pub struct SessionRegistry {
    slots: Mutex<Table>,
    /// Signalled when a start finished.
    started: Condvar,
    /// Receives the dialogs and progress of every session started from now on.
    prompts: Mutex<Option<PromptSink>>,
    /// Sessions that stay for a while without another owner.
    linger: Arc<Linger>,
}

impl SessionRegistry {
    /// Keeps the running `session` of `key` for `time` when nobody else owns it.
    pub(crate) fn keep(&self, key: &SessionKey, session: Arc<Session>, time: Duration) {
        if session.is_running() {
            self.linger.keep(key, session, time);
        }
    }

    /// Explicit retry clears only a dead slot. Other tabs may already have restarted it.
    pub(crate) fn retry(&self, key: &SessionKey) {
        let mut table = self.slots();
        if matches!(
            existing(&mut table.slots, key),
            Err(ExtensionError::Stopped)
        ) {
            table.slots.remove(key);
        }
    }

    fn slots(&self) -> MutexGuard<'_, Table> {
        self.slots.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Returns the running session for `key`, or starts one with `start`.
    ///
    /// `start` runs without holding the registry lock; callers that want the same session
    /// meanwhile wait for it. A start that overlaps with [`Self::stop_extension`] or
    /// [`Self::close_window`] for its key is closed and fails.
    ///
    /// # Errors
    /// [`ExtensionError::Stopped`] after the session for `key` failed (until
    /// [`Self::stop_extension`]); otherwise the error from `start`, which also marks `key` failed.
    pub fn acquire(
        &self,
        key: &SessionKey,
        start: impl FnOnce() -> Result<Session, ExtensionError>,
    ) -> Result<Arc<Session>, ExtensionError> {
        let epoch = {
            let mut slots = self.slots();
            let epoch = slots.epoch(key);
            loop {
                if let Some(session) = existing(&mut slots.slots, key)? {
                    return Ok(session);
                }
                if slots.starting.insert(key.clone()) {
                    break epoch;
                }
                slots = self
                    .started
                    .wait(slots)
                    .unwrap_or_else(PoisonError::into_inner);
                if slots.epoch(key) != epoch {
                    return Err(ExtensionError::Stopped);
                }
            }
        };
        let _starting = Starting {
            registry: self,
            key,
        };
        let sink = self
            .prompts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let started = start().inspect(|session| {
            if let Some(sink) = sink {
                session.on_prompt(key.clone(), sink);
            }
        });
        let mut slots = self.slots();
        if slots.epoch(key) != epoch {
            drop(slots);
            if let Ok(session) = started {
                session.close();
            }
            return Err(ExtensionError::Stopped);
        }
        let session = match started {
            Ok(session) => Arc::new(session),
            Err(error) => {
                slots.slots.insert(key.clone(), Slot::Failed);
                return Err(error);
            }
        };
        let slot = Slot::Live {
            session: Arc::downgrade(&session),
            outcome: session.outcome(),
        };
        slots.slots.insert(key.clone(), slot);
        Ok(session)
    }

    /// Stops every session of `extension_id` in all windows and forgets earlier failures, after
    /// the extension was disabled, updated or removed. Owners still holding a session get
    /// [`ExtensionError::Stopped`] from it. Does not wait for the processes to exit.
    pub fn stop_extension(&self, extension_id: &str) {
        let stopped = {
            let mut slots = self.slots();
            *slots
                .extension_epochs
                .entry(extension_id.to_owned())
                .or_default() += 1;
            slots.take(|key| key.extension_id == extension_id)
        };
        self.linger.release(|key| key.extension_id == extension_id);
        for session in stopped {
            session.disable();
        }
    }

    /// Lets `extension_id` start again after its session failed, for example when the user
    /// reloads the extensions. Running sessions stay.
    pub fn forget_failures(&self, extension_id: &str) {
        self.slots().slots.retain(|key, slot| {
            key.extension_id != extension_id
                || match slot {
                    Slot::Failed => false,
                    Slot::Live { outcome, .. } => {
                        !outcome.get().copied().is_some_and(SessionEnd::is_failure)
                    }
                }
        });
    }

    /// Routes the dialogs and progress of every session this registry starts to `sink`. Set it
    /// before the first [`Self::acquire`]; sessions already running keep their earlier sink.
    pub fn on_prompt(&self, sink: PromptSink) {
        *self.prompts.lock().unwrap_or_else(PoisonError::into_inner) = Some(sink);
    }

    /// Sends the user's answer to a dialog shown by the session for `key`.
    ///
    /// # Errors
    /// [`ExtensionError::Stopped`] when that session no longer runs, or the error from
    /// [`Session::answer`].
    pub fn answer(
        &self,
        key: &SessionKey,
        answer: creso_extension_api::dialog::Answer,
    ) -> Result<(), ExtensionError> {
        self.live(key)
            .ok_or(ExtensionError::Stopped)?
            .answer(answer)
    }

    /// Asks the session for `key` to cancel request `id` (see [`Session::cancel_request`]).
    pub fn cancel_request(&self, key: &SessionKey, id: u64) {
        if let Some(session) = self.live(key) {
            session.cancel_request(id);
        }
    }

    fn live(&self, key: &SessionKey) -> Option<Arc<Session>> {
        match self.slots().slots.get(key)? {
            Slot::Live { session, .. } => session.upgrade().filter(|session| session.is_running()),
            Slot::Failed => None,
        }
    }

    /// Whether a session of `extension_id` runs in `window`.
    pub fn has_session(&self, window: u64, extension_id: &str) -> bool {
        self.slots().slots.iter().any(|(key, slot)| {
            key.window == window
                && key.extension_id == extension_id
                && matches!(slot, Slot::Live { session, .. }
                    if session.upgrade().is_some_and(|session| session.is_running()))
        })
    }

    /// Sends new setting values to every running session of `extension_id` in `window`.
    /// Sessions that stopped or do not read are skipped; they get the values when they start.
    pub fn push_settings(
        &self,
        window: u64,
        extension_id: &str,
        settings: &creso_extension_api::settings::Settings,
    ) {
        let sessions: Vec<Arc<Session>> = self
            .slots()
            .slots
            .iter()
            .filter(|(key, _)| key.window == window && key.extension_id == extension_id)
            .filter_map(|(_, slot)| match slot {
                Slot::Live { session, .. } => session.upgrade(),
                Slot::Failed => None,
            })
            .collect();
        for session in sessions {
            if let Err(error) = session.send_settings(settings.clone()) {
                tracing::debug!(extension = extension_id, %error, "settings not sent to session");
            }
        }
    }

    /// Closes every session owned by `window`, for example when it closes. Does not wait.
    pub fn close_window(&self, window: u64) {
        let closed = {
            let mut slots = self.slots();
            *slots.window_epochs.entry(window).or_default() += 1;
            slots.take(|key| key.window == window)
        };
        self.linger.release(|key| key.window == window);
        for session in closed {
            session.close();
        }
    }

    /// Sessions that are running and still owned.
    pub fn running(&self) -> usize {
        self.slots()
            .slots
            .values()
            .filter(|slot| match slot {
                Slot::Live { session, .. } => session.upgrade().is_some_and(|s| s.is_running()),
                Slot::Failed => false,
            })
            .count()
    }
}

/// Removes a key from the starting ones and wakes the callers that wait for it, also when the
/// start failed.
struct Starting<'a> {
    registry: &'a SessionRegistry,
    key: &'a SessionKey,
}

impl Drop for Starting<'_> {
    fn drop(&mut self) {
        self.registry.slots().starting.remove(self.key);
        self.registry.started.notify_all();
    }
}

/// The running session stored for `key`. Marks the key failed when its session crashed, even
/// after every owner dropped it.
fn existing(
    slots: &mut HashMap<SessionKey, Slot>,
    key: &SessionKey,
) -> Result<Option<Arc<Session>>, ExtensionError> {
    let (session, failed) = match slots.get(key) {
        None => return Ok(None),
        Some(Slot::Failed) => return Err(ExtensionError::Stopped),
        Some(Slot::Live { session, outcome }) => (
            session.upgrade(),
            outcome.get().copied().is_some_and(SessionEnd::is_failure),
        ),
    };
    if failed {
        slots.insert(key.clone(), Slot::Failed);
        return Err(ExtensionError::Stopped);
    }
    match session {
        Some(session) if session.is_running() => Ok(Some(session)),
        // The last owner left, or the host closed it: start a fresh one.
        _ => {
            slots.remove(key);
            Ok(None)
        }
    }
}
