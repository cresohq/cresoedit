//! Records the file changes of one project on a thread of its own.

use std::io;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use async_channel::Receiver;
use creso_chats_client::turns::TurnActivity;
use creso_history::{ChatFileChange, HistoryStore};
use creso_projects::ProjectWatcher;
use tracing::warn;

/// How often changes are written. They keep the time at which they happened.
const PAUSE: Duration = Duration::from_secs(1);
/// How long the system may take to report the last changes.
const LAST_EVENTS: Duration = Duration::from_millis(100);

enum Job {
    Note(TurnActivity),
    ChangesOf(String, async_channel::Sender<Vec<ChatFileChange>>),
}

/// Records until it is stopped.
#[derive(Debug)]
pub(super) struct Recorder {
    jobs: mpsc::Sender<Job>,
    thread: JoinHandle<()>,
}

/// A recorder that writes what it saw last.
#[derive(Debug)]
pub(super) struct Ending(JoinHandle<()>);

impl Ending {
    pub(super) fn is_over(&self) -> bool {
        self.0.is_finished()
    }

    pub(super) fn wait(self) {
        if self.0.join().is_err() {
            warn!("Recording the local history failed");
        }
    }
}

impl Recorder {
    /// `claims`: what the running turns announced before.
    pub(super) fn start(store: HistoryStore, claims: Vec<TurnActivity>) -> io::Result<Self> {
        let (jobs, work) = mpsc::channel();
        let thread = thread::Builder::new()
            .name(String::from("creso-history"))
            .spawn(move || run(&store, claims, &work))?;
        Ok(Self { jobs, thread })
    }

    pub(super) fn note(&self, activity: TurnActivity) {
        self.send(Job::Note(activity));
    }

    /// The files the turns of a chat changed. The receiver closes when that is not known.
    pub(super) fn changes_of(&self, chat_id: &str) -> Receiver<Vec<ChatFileChange>> {
        let (reply, changes) = async_channel::bounded(1);
        self.send(Job::ChangesOf(chat_id.to_owned(), reply));
        changes
    }

    fn send(&self, job: Job) {
        if self.jobs.send(job).is_err() {
            warn!("The local history is not recorded any more");
        }
    }

    pub(super) fn stop(self) -> Ending {
        Ending(self.thread)
    }
}

#[expect(clippy::disallowed_methods, reason = "this thread only records")]
fn run(store: &HistoryStore, claims: Vec<TurnActivity>, jobs: &mpsc::Receiver<Job>) {
    let watcher = ProjectWatcher::start(store.root())
        .inspect_err(|err| warn!(%err, "The local history does not hear of changes"))
        .ok();
    let feed = watcher.as_ref().map(ProjectWatcher::change_feed);
    if let Some(feed) = &feed {
        feed.set_listening(true);
    }
    // Waits for an editor that closes.
    if let Err(err) = store.start_session() {
        warn!(%err, "Local history could not start");
        store.release();
        return;
    }
    for activity in claims {
        activity.record(store);
    }
    let write = || {
        let Some(batch) = feed.as_ref().and_then(|feed| feed.take()) else {
            return;
        };
        let written = if batch.overflowed() {
            store.resync().map(|()| 0)
        } else {
            store.record_changes(&batch.into_changes())
        };
        if let Err(err) = written {
            warn!(%err, "Local history could not record file changes");
        }
    };
    loop {
        match jobs.recv_timeout(PAUSE) {
            Ok(Job::Note(activity)) => activity.record(store),
            Ok(Job::ChangesOf(chat_id, reply)) => {
                write();
                match store.chat_changes(&chat_id) {
                    // Nobody waits any more when the chat was closed.
                    Ok(changes) => drop(reply.try_send(changes)),
                    Err(err) => {
                        warn!(%err, "Local history could not list the files a chat changed");
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) => write(),
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    if feed.is_some() {
        thread::sleep(LAST_EVENTS);
    }
    write();
    store.release();
}
