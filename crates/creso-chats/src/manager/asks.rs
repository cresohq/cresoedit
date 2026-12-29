//! Tells the user that an agent waits for an answer while no program is open that shows it.
//!
//! Each question is told once: whoever closes the editor with an open question hears of it one
//! time more, and not again after that.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::io;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::Duration;

use creso_chats_client::asks::{AgentAsks, TellAsks};
use creso_core::launch::ChatLink;
use tokio::task::JoinHandle;
use tokio::time::Instant;
use tracing::warn;

use super::thread::run_here;
use crate::agent_registry::OpenQuestion;

/// Pauses before it is tried again to tell a question. The first time macOS asks the user whether
/// CresoEdit may tell anything at all, and the answer may take longer than one try.
const TRIES_AFTER: [Duration; 3] = [
    Duration::from_secs(60),
    Duration::from_mins(5),
    Duration::from_mins(30),
];
/// An editor that starts again is not a closed one.
const ALONE: Duration = Duration::from_secs(10);

pub(super) struct Asks {
    tell: TellAsks,
    /// How long to be alone before something is told.
    wait: Duration,
    /// Since when no program is connected.
    alone_since: Cell<Option<Instant>>,
    /// The questions that were told, and what ends the notification of each.
    told: RefCell<BTreeMap<OpenQuestion, Option<Sender<()>>>>,
    /// Looks again when it was alone for long enough.
    timer: RefCell<Option<JoinHandle<()>>>,
}

impl Asks {
    pub(super) fn new(tell: TellAsks) -> Self {
        Self {
            tell,
            wait: ALONE,
            alone_since: Cell::default(),
            told: RefCell::default(),
            timer: RefCell::default(),
        }
    }

    /// Looks at the open `questions`. `look` is called when it is time for the next look, should
    /// nothing else happen.
    pub(super) fn look(
        &self,
        questions: Vec<OpenQuestion>,
        alone: bool,
        wanted: bool,
        look: impl Fn() + 'static,
    ) {
        let mut told = self.told.borrow_mut();
        told.retain(|question, _| questions.contains(question));
        if !alone {
            self.alone_since.set(None);
            // The program that came shows them.
            told.values_mut().for_each(|shown| *shown = None);
            return;
        }
        let since = self.alone_since.get().unwrap_or_else(Instant::now);
        self.alone_since.set(Some(since));
        let new = questions.into_iter();
        let new: Vec<_> = new.filter(|new| !told.contains_key(new)).collect();
        if new.is_empty() {
            return;
        }
        let left = self.wait.saturating_sub(since.elapsed());
        if !left.is_zero() {
            self.look_after(left, look);
            return;
        }
        for question in new {
            let shown = wanted.then(|| self.show(&question));
            let shown = shown.transpose().unwrap_or_else(|err| {
                warn!(%err, "Could not tell that an agent waits for an answer");
                None
            });
            told.insert(question, shown);
        }
    }

    fn look_after(&self, wait: Duration, look: impl Fn() + 'static) {
        let mut timer = self.timer.borrow_mut();
        if timer.as_ref().is_some_and(|timer| !timer.is_finished()) {
            return;
        }
        *timer = Some(run_here(async move {
            tokio::time::sleep(wait).await;
            look();
        }));
    }

    /// Shows it on a thread of its own, until the sender is dropped.
    fn show(&self, question: &OpenQuestion) -> io::Result<Sender<()>> {
        let asks = AgentAsks {
            chat: ChatLink {
                project: question.project.clone(),
                chat_id: question.chat_id.clone(),
            },
            title: question.title.clone(),
            program: creso_manager::own_program()?,
        };
        let (shows, ended) = channel();
        let tell = self.tell;
        thread::Builder::new()
            .name(String::from("creso-asks"))
            .spawn(move || show(tell, &asks, &ended, &TRIES_AFTER))?;
        Ok(shows)
    }
}

fn show(tell: TellAsks, asks: &AgentAsks, ended: &Receiver<()>, tries_after: &[Duration]) {
    let mut shown = tell(asks);
    for pause in tries_after {
        if shown.is_some() || ended.recv_timeout(*pause) != Err(RecvTimeoutError::Timeout) {
            break;
        }
        shown = tell(asks);
    }
    // It never says anything: it is dropped.
    let _ = ended.recv();
    drop(shown);
}

#[cfg(test)]
mod tests;
