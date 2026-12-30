//! When the manager continues as another program: its file was replaced, or a newer program
//! connected.
//!
//! The file is looked at whenever something happens in the manager, and when the system reports
//! a change in its folder. Nothing polls.

use std::ffi::OsStr;
use std::fs::File;
use std::future::pending;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use notify::{Config, Event, EventKindMask, RecommendedWatcher, RecursiveMode, Watcher as _};
use tokio::sync::Notify;
use tokio::time::{Instant, sleep_until};
use tracing::{info, warn};

use crate::greeting::Greeting;
use crate::place::Place;
use crate::program::{self, FileId};
use crate::session::Session;
pub(crate) use crate::successor::{Successor, before, listens};

/// How long a new file has to stay the same: it may still be written.
const SETTLED: Duration = Duration::from_secs(1);
/// How long a new program may take to introduce itself.
const GREETING_LIMIT: Duration = Duration::from_secs(20);
/// How long a program that did not start is left alone, unless its file changes.
const FAILED_PAUSE: Duration = Duration::from_mins(10);
/// How long the program may be missing: an update removes it before it writes the new one.
const GONE_LIMIT: Duration = Duration::from_mins(1);
/// Pause before the next try when another program is just starting a manager.
const BUSY_PAUSE: Duration = Duration::from_secs(2);

/// One file at one path.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Found {
    path: PathBuf,
    file: FileId,
}

#[derive(Debug)]
pub(crate) struct Change {
    own: Option<Found>,
    /// A newer program that connected.
    newer: Option<PathBuf>,
    /// The other program that is there now, and since when.
    seen: Option<(Found, Instant)>,
    failed: Option<(Found, Instant)>,
    gone_since: Option<Instant>,
    /// Its messages differ: it starts once nobody is connected.
    needs_nobody: bool,
    starting: Option<(Successor, Instant)>,
    wake_at: Option<Instant>,
    session: Session,
    happened: Arc<Notify>,
    _watcher: Option<RecommendedWatcher>,
}

impl Change {
    /// Without `enabled` nothing is ever looked at.
    pub(crate) fn new(enabled: bool) -> Self {
        let own = enabled.then(program::own).and_then(|own| {
            own.inspect_err(|err| warn!(%err, "The chat manager does not know its program"))
                .ok()
        });
        let own = own.and_then(|path| {
            let file = FileId::running(&path)?;
            Some(Found { path, file })
        });
        let session = if enabled {
            Session::open()
        } else {
            Session::default()
        };
        let happened = Arc::<Notify>::default();
        let watched = own.iter().map(|own| watch_point(&own.path));
        let watched: Vec<PathBuf> = watched.chain(session.file()).collect();
        Self {
            own,
            newer: None,
            seen: None,
            failed: None,
            gone_since: None,
            needs_nobody: false,
            starting: None,
            wake_at: None,
            session,
            _watcher: watch(&watched, Arc::clone(&happened)),
            happened,
        }
    }

    /// A newer program connected.
    pub(crate) fn newer_program(&mut self, program: PathBuf) {
        self.newer = Some(program);
    }

    /// Looks at the files. Returns whether another program waits for the work to end. One that
    /// waits for the connected programs (`alone`: there are none) holds nothing up.
    pub(crate) fn look(&mut self, alone: bool) -> bool {
        self.session.look();
        let Some(own) = &self.own else {
            return false;
        };
        let now = Instant::now();
        let at = |path: &PathBuf| {
            let file = FileId::of(path)?;
            Some(Found {
                path: path.clone(),
                file,
            })
        };
        let there = at(&own.path);
        self.gone_since = match there {
            Some(_) => None,
            None => self.gone_since.or(Some(now)),
        };
        let newer = self.newer.as_ref().filter(|newer| **newer != own.path);
        let other = newer.and_then(at).into_iter().chain(there).find(|found| {
            found.file != own.file
                && !self.failed.as_ref().is_some_and(|(failed, since)| {
                    failed == found && now.duration_since(*since) < FAILED_PAUSE
                })
        });
        self.seen = other.map(|found| match self.seen.take() {
            Some((seen, since)) if seen == found => (seen, since),
            _ => {
                self.needs_nobody = false;
                (found, now)
            }
        });
        let settled = self.seen.as_ref().map(|(_, since)| *since + SETTLED);
        let waits = settled.is_some_and(|settled| settled <= now);
        self.wake_at = [
            settled.filter(|settled| *settled > now),
            // Afterwards only the last client matters.
            self.gone_since
                .map(|since| since + GONE_LIMIT)
                .filter(|over| *over > now),
            self.starting
                .as_ref()
                .map(|(_, since)| *since + GREETING_LIMIT),
            self.session.next_look(now),
        ]
        .into_iter()
        .flatten()
        .min();
        waits && (alone || !self.needs_nobody)
    }

    /// Whether nobody needs this manager any more: the user signed out, or the program was
    /// removed.
    pub(crate) fn is_over(&self) -> bool {
        let removed = self
            .gone_since
            .is_some_and(|since| since.elapsed() >= GONE_LIMIT);
        removed || self.session.is_over()
    }

    /// Starts the other program unless it starts already. Returns `false` when that
    /// failed.
    pub(crate) fn start(&mut self) -> bool {
        if self.starting.is_some() {
            return true;
        }
        let Some((found, _)) = &self.seen else {
            return true;
        };
        info!(program = %found.path.display(), "The chat manager continues as another program");
        match Successor::start(&found.path) {
            Ok(successor) => {
                let now = Instant::now();
                self.starting = Some((successor, now));
                self.wake_at = Some(now + GREETING_LIMIT);
                true
            }
            Err(err) => {
                self.failed(&err.to_string());
                false
            }
        }
    }

    /// The other program does not work: this one goes on.
    pub(crate) fn failed(&mut self, why: &str) {
        self.starting = None;
        if let Some((found, _)) = self.seen.take() {
            warn!(why, program = %found.path.display(), "The new program does not start as the chat manager: this one goes on");
            self.failed = Some((found, Instant::now()));
        }
    }

    /// The other program said `greeting`, this one says `own`. Returns it when it is time to hand
    /// over, with the lock that keeps everybody else from starting a manager. `alone`: nobody is
    /// connected.
    pub(crate) fn hand_over(
        &mut self,
        greeting: &Greeting,
        own: &Greeting,
        alone: bool,
        place: &Place,
    ) -> Option<(Successor, File)> {
        let (successor, _) = self.starting.take()?;
        let seen = self.seen.as_ref().map(|(found, _)| &found.path);
        let is_own = seen == self.own.as_ref().map(|own| &own.path);
        if !is_own && !greeting.is_newer_than(own) {
            self.failed("it is not newer");
            return None;
        }
        if greeting.protocol != own.protocol && !alone {
            // The programs that are connected would not understand it.
            self.needs_nobody = true;
            return None;
        }
        match place.lock_start() {
            Ok(Some(lock)) => Some((successor, lock)),
            Ok(None) => {
                if let Some((_, since)) = &mut self.seen {
                    *since = Instant::now() + BUSY_PAUSE;
                }
                None
            }
            Err(err) => {
                self.failed(&err.to_string());
                None
            }
        }
    }

    /// Waits until there is something to look at, or the other program said its greeting. Can be
    /// dropped and called again.
    pub(crate) async fn next(&mut self) -> Option<Greeting> {
        let wake_at = self.wake_at;
        let timer = async move {
            match wake_at {
                Some(at) => sleep_until(at).await,
                None => pending().await,
            }
        };
        let greeting = async {
            match &mut self.starting {
                Some((successor, _)) => successor.greeting().await,
                None => pending().await,
            }
        };
        let failed = tokio::select! {
            () = self.happened.notified() => return None,
            () = timer => self.starting.as_ref().is_some_and(|(_, since)| since.elapsed() >= GREETING_LIMIT),
            greeting = greeting => match greeting {
                Some(greeting) => return Some(greeting),
                None => true,
            },
        };
        if failed {
            self.failed("it does not answer");
        }
        None
    }
}

/// What changes when the program is replaced: its file, or the whole app on macOS.
fn watch_point(program: &Path) -> PathBuf {
    let app = program
        .ancestors()
        .find(|path| path.extension() == Some(OsStr::new("app")));
    app.unwrap_or(program).to_owned()
}

/// The paths an event can have for `files`: macOS reports the real folder, for example
/// `/private/var` for `/var`.
fn reported_names(files: &[PathBuf]) -> Vec<PathBuf> {
    let real = |file: &PathBuf| Some(file.parent()?.canonicalize().ok()?.join(file.file_name()?));
    let mut names: Vec<PathBuf> = files.iter().filter_map(real).collect();
    names.extend_from_slice(files);
    names
}

/// Whether `event` may tell of a change of one of the files `names`.
fn concerns(event: &Event, names: &[PathBuf]) -> bool {
    // Something was missed: macOS then names a folder above, and others no path at all.
    event.need_rescan()
        || event.paths.is_empty()
        || event.paths.iter().any(|path| names.contains(path))
}

/// Notifies `happened` when one of `files` changes. Its folder is watched: a file that is replaced
/// is another one.
fn watch(files: &[PathBuf], happened: Arc<Notify>) -> Option<RecommendedWatcher> {
    if files.is_empty() {
        return None;
    }
    let names = reported_names(files);
    let heard = move |event: notify::Result<notify::Event>| {
        if event.map_or(true, |event| concerns(&event, &names)) {
            happened.notify_one();
        }
    };
    // Not when a program in the folder is started or read: that happens all the time.
    let kinds = EventKindMask::CREATE | EventKindMask::REMOVE | EventKindMask::MODIFY_NAME;
    let config = Config::default().with_event_kinds(kinds);
    let mut watcher = RecommendedWatcher::new(heard, config)
        .inspect_err(|err| warn!(%err, "The chat manager does not hear of updates"))
        .ok()?;
    for folder in files.iter().filter_map(|file| file.parent()) {
        if let Err(err) = watcher.watch(folder, RecursiveMode::NonRecursive) {
            warn!(%err, folder = %folder.display(), "The chat manager does not hear of updates");
        }
    }
    Some(watcher)
}

#[cfg(test)]
mod tests;
