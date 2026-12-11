//! Timestamped per-file change feed for consumers that must see every change (local history).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::SystemTime;

use notify::{Event, EventKind};

use super::{MAX_PENDING_PATHS, WatchRoots};

/// Changed files since the last [`ChangeFeed::take`], with the time of their latest event.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct FeedBatch {
    changes: HashMap<PathBuf, SystemTime>,
    overflowed: bool,
}

impl FeedBatch {
    /// Whether events were lost (watcher overflow or imprecise event), so consumers must
    /// re-synchronize instead of trusting the individual paths.
    pub const fn overflowed(&self) -> bool {
        self.overflowed
    }

    /// Changed paths with the time of their latest event.
    pub fn into_changes(self) -> Vec<(PathBuf, SystemTime)> {
        self.changes.into_iter().collect()
    }

    fn record(&mut self, roots: &WatchRoots, event: &Event, now: SystemTime) {
        if self.overflowed {
            return;
        }
        if event.need_rescan() || event.paths.is_empty() {
            self.overflow();
            return;
        }
        for path in event.paths.iter().filter(|path| !roots.is_ignored(path)) {
            self.changes.insert(path.clone(), now);
        }
        if self.changes.len() > MAX_PENDING_PATHS {
            self.overflow();
        }
    }

    fn overflow(&mut self) {
        self.changes.clear();
        self.overflowed = true;
    }
}

/// Shared between the watcher thread and one consumer. Idle polls only read an atomic flag.
///
/// Events are only collected while a consumer is listening ([`ChangeFeed::set_listening`]), so a
/// feed nobody reads costs one atomic load per watcher event.
#[derive(Debug, Default)]
pub struct ChangeFeed {
    listening: AtomicBool,
    pending: AtomicBool,
    batch: Mutex<FeedBatch>,
}

impl ChangeFeed {
    /// Starts or stops collecting events. Stopping drops what was collected.
    pub fn set_listening(&self, listening: bool) {
        self.listening.store(listening, Ordering::Release);
        if !listening {
            self.pending.store(false, Ordering::Release);
            *self.batch.lock().unwrap_or_else(PoisonError::into_inner) = FeedBatch::default();
        }
    }

    fn is_listening(&self) -> bool {
        self.listening.load(Ordering::Acquire)
    }

    /// Takes the accumulated changes, or `None` without locking when nothing happened.
    pub fn take(&self) -> Option<FeedBatch> {
        if !self.pending.swap(false, Ordering::AcqRel) {
            return None;
        }
        let mut batch = self.batch.lock().unwrap_or_else(PoisonError::into_inner);
        Some(std::mem::take(&mut *batch))
    }

    pub(super) fn record(&self, roots: &WatchRoots, event: &Event, now: SystemTime) {
        if !self.is_listening() {
            return;
        }
        if !matches!(
            event.kind,
            EventKind::Create(_) | EventKind::Remove(_) | EventKind::Modify(_)
        ) {
            return;
        }
        self.batch
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .record(roots, event, now);
        self.pending.store(true, Ordering::Release);
    }

    pub(super) fn overflow(&self) {
        if !self.is_listening() {
            return;
        }
        self.batch
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .overflow();
        self.pending.store(true, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::{Duration, SystemTime};

    use notify::event::{CreateKind, Flag, ModifyKind};
    use notify::{Event, EventKind};

    use super::{ChangeFeed, WatchRoots};

    fn roots() -> WatchRoots {
        WatchRoots {
            given: PathBuf::from("/p"),
            canonical: None,
        }
    }

    #[test]
    fn keeps_the_latest_event_time_and_skips_internal_paths() {
        let feed = ChangeFeed::default();
        feed.set_listening(true);
        assert_eq!(feed.take(), None);
        let start = SystemTime::UNIX_EPOCH;
        let later = start + Duration::from_secs(1);
        let event = |path: &str| {
            Event::new(EventKind::Modify(ModifyKind::Any)).add_path(PathBuf::from(path))
        };
        let roots = roots();
        feed.record(&roots, &event("/p/a.rs"), start);
        feed.record(&roots, &event("/p/a.rs"), later);
        feed.record(&roots, &event("/p/.git/index"), later);
        feed.record(
            &roots,
            &Event::new(EventKind::Access(notify::event::AccessKind::Any)),
            later,
        );
        let batch = feed.take();
        assert_eq!(
            batch.map(super::FeedBatch::into_changes),
            Some(vec![(PathBuf::from("/p/a.rs"), later)])
        );
        assert_eq!(feed.take(), None);
    }

    #[test]
    fn rescans_and_overflows_are_reported() {
        let feed = ChangeFeed::default();
        feed.set_listening(true);
        let rescan = Event::new(EventKind::Create(CreateKind::Any))
            .add_path(PathBuf::from("/p/a.rs"))
            .set_flag(Flag::Rescan);
        feed.record(&roots(), &rescan, SystemTime::UNIX_EPOCH);
        assert!(feed.take().is_some_and(|batch| batch.overflowed()));
        feed.overflow();
        assert!(feed.take().is_some_and(|batch| batch.overflowed()));
    }

    #[test]
    fn collects_nothing_while_nobody_listens() {
        let feed = ChangeFeed::default();
        let event = Event::new(EventKind::Modify(ModifyKind::Any)).add_path(PathBuf::from("/p/a"));
        let roots = roots();
        feed.record(&roots, &event, SystemTime::UNIX_EPOCH);
        feed.overflow();
        assert_eq!(feed.take(), None);

        feed.set_listening(true);
        feed.record(&roots, &event, SystemTime::UNIX_EPOCH);
        feed.set_listening(false);
        assert_eq!(feed.take(), None, "stopping drops collected events");
    }
}
