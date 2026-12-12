//! Reuses the enriched search path between child-process spawns.
//!
//! Building it checks up to 23 install folders on disk. Agent CLI probes, spawns, and Git calls
//! need it many times in a row, so the result is kept while the process `PATH` and the home
//! directory stay the same, for at most [`MAX_AGE`]. The age limit picks up folders a tool
//! installed outside the app (`~/.cargo/bin` after installing Rust); installs run by the app
//! call [`super::invalidate`] so their folders count at once.

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// How long a computed search path is reused.
pub(super) const MAX_AGE: Duration = Duration::from_secs(30);

/// Inputs the search path is computed from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Key {
    /// The process `PATH`.
    pub(super) process_path: Option<OsString>,
    /// The user's home directory.
    pub(super) home: Option<PathBuf>,
}

/// A computed search path, as folders and joined into a `PATH` value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Enriched {
    /// Folders in search order.
    pub(super) dirs: Arc<[PathBuf]>,
    /// [`Self::dirs`] joined into a `PATH` value.
    pub(super) joined: OsString,
}

#[derive(Debug)]
struct Entry {
    key: Key,
    computed_at: Instant,
    value: Enriched,
}

/// The last computed search path and what it was computed from.
#[derive(Debug, Default)]
pub(super) struct Cache {
    entry: Mutex<Option<Entry>>,
}

impl Cache {
    /// An empty cache.
    pub(super) const fn new() -> Self {
        Self {
            entry: Mutex::new(None),
        }
    }

    /// The cached value for `key` when it is younger than [`MAX_AGE`] at `now`, otherwise the
    /// result of `compute`, which then replaces it.
    pub(super) fn get(
        &self,
        key: Key,
        now: Instant,
        compute: impl FnOnce(&Key) -> Enriched,
    ) -> Enriched {
        let mut entry = self.entry.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(cached) = entry.as_ref().filter(|cached| {
            cached.key == key && now.saturating_duration_since(cached.computed_at) < MAX_AGE
        }) {
            return cached.value.clone();
        }
        let value = compute(&key);
        *entry = Some(Entry {
            key,
            computed_at: now,
            value: value.clone(),
        });
        value
    }

    /// Drops the cached value, so the next [`Self::get`] computes it again.
    pub(super) fn clear(&self) {
        *self.entry.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::ffi::OsString;
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    use super::{Cache, Enriched, Key, MAX_AGE};

    fn key(path: &str) -> Key {
        Key {
            process_path: Some(OsString::from(path)),
            home: Some(PathBuf::from("/home/me")),
        }
    }

    fn counting(calls: &Cell<u32>) -> impl FnOnce(&Key) -> Enriched + '_ {
        move |key| {
            calls.set(calls.get() + 1);
            let joined = key.process_path.clone().unwrap_or_default();
            Enriched {
                dirs: vec![PathBuf::from(&joined)].into(),
                joined,
            }
        }
    }

    #[test]
    fn same_inputs_reuse_the_computed_path() {
        let cache = Cache::new();
        let calls = Cell::new(0);
        let start = Instant::now();
        let first = cache.get(key("/a"), start, counting(&calls));
        let again = cache.get(key("/a"), start + Duration::from_secs(1), counting(&calls));
        assert_eq!(first, again);
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn a_changed_path_or_home_computes_again() {
        let cache = Cache::new();
        let calls = Cell::new(0);
        let now = Instant::now();
        cache.get(key("/a"), now, counting(&calls));
        let changed = cache.get(key("/b"), now, counting(&calls));
        assert_eq!(changed.joined, OsString::from("/b"));
        let other_home = Key {
            home: Some(PathBuf::from("/home/other")),
            ..key("/b")
        };
        cache.get(other_home, now, counting(&calls));
        assert_eq!(calls.get(), 3);
    }

    #[test]
    fn an_old_or_cleared_path_computes_again() {
        let cache = Cache::new();
        let calls = Cell::new(0);
        let start = Instant::now();
        cache.get(key("/a"), start, counting(&calls));
        cache.get(key("/a"), start + MAX_AGE, counting(&calls));
        assert_eq!(calls.get(), 2);
        cache.clear();
        cache.get(key("/a"), start + MAX_AGE, counting(&calls));
        assert_eq!(calls.get(), 3);
    }
}
