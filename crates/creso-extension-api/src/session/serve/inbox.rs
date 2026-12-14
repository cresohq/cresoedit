//! Messages waiting for the serve loop: host messages, refresh notices, dialogs and
//! cancellations.

use std::collections::{HashSet, VecDeque};
use std::io;
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, TrySendError};

use super::super::{HostMessage, MAX_NAME, valid_name};
use crate::dialog::Dialog;

/// Host messages read ahead while a request runs. A full buffer stops reading stdin, so a busy
/// extension pushes back on the host instead of buffering without limit.
pub(super) const READ_AHEAD: usize = 64;
/// Distinct views with an unsent refresh request.
const MAX_REFRESHES: usize = 32;
/// Dialogs from other threads waiting to be written; the oldest is dropped beyond this.
const MAX_DIALOGS: usize = 8;

/// Everything that can wake the serve loop.
#[derive(Debug)]
pub(super) enum Input {
    Host(io::Result<HostMessage>),
    /// The host closed stdin.
    End,
    Refresh(String),
    Dialog(Box<Dialog>),
}

/// What the loop does next.
#[derive(Debug)]
pub(super) enum Step {
    Host(HostMessage),
    Refresh(String),
    Dialog(Box<Dialog>),
}

/// Asks the host to render a view again. Cheap to clone and usable from any thread.
#[derive(Debug, Clone)]
pub struct Notifier(pub(super) SyncSender<Input>);

impl Notifier {
    /// Requests a new render of `view` (its manifest id). The host renders only visible views
    /// and limits how often. Returns `false` when the request could not be queued.
    pub fn refresh(&self, view: &str) -> bool {
        if !valid_name(view) || view.len() > MAX_NAME {
            return false;
        }
        match self.0.try_send(Input::Refresh(view.to_owned())) {
            Ok(()) => true,
            Err(TrySendError::Full(_) | TrySendError::Disconnected(_)) => false,
        }
    }

    /// Asks the host to show `dialog` (see [`crate::dialog`]). Returns `false` when the dialog
    /// is invalid or could not be queued.
    pub fn show(&self, dialog: Dialog) -> bool {
        dialog.validate().is_ok() && self.0.try_send(Input::Dialog(Box::new(dialog))).is_ok()
    }
}

#[derive(Debug)]
pub(super) struct Inbox {
    pub(super) receiver: Receiver<Input>,
    queued: VecDeque<HostMessage>,
    /// Refreshes that arrived while a request ran; written after it.
    pub(super) refreshes: Vec<String>,
    /// Dialogs from other threads; written before the next host message.
    dialogs: VecDeque<Box<Dialog>>,
    /// Cancelled ids of the running request and of queued requests.
    pub(super) cancelled: HashSet<u64>,
    pub(super) current: Option<u64>,
    /// No more messages will arrive: shutdown, end of input or a read error.
    closed: bool,
    /// The host asked the process to exit; queued requests are dropped unanswered.
    pub(super) shutdown: bool,
    pub(super) error: Option<io::Error>,
}

impl Inbox {
    pub(super) fn new(receiver: Receiver<Input>) -> Self {
        Self {
            receiver,
            queued: VecDeque::new(),
            refreshes: Vec::new(),
            dialogs: VecDeque::new(),
            cancelled: HashSet::new(),
            current: None,
            closed: false,
            shutdown: false,
            error: None,
        }
    }

    /// Moves everything that has arrived into the queue and records cancellations.
    pub(super) fn poll(&mut self) {
        // Stop draining when the queue is full, so the read-ahead limit keeps pushing back.
        while !self.closed && self.queued.len() < READ_AHEAD {
            match self.receiver.try_recv() {
                Ok(input) => self.accept(input),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => self.closed = true,
            }
        }
    }

    /// Waits for the next step.
    pub(super) fn next(&mut self) -> Option<Step> {
        loop {
            if let Some(view) = self.refreshes.pop() {
                return Some(Step::Refresh(view));
            }
            if let Some(dialog) = self.dialogs.pop_front() {
                return Some(Step::Dialog(dialog));
            }
            if let Some(message) = self.queued.pop_front() {
                return Some(Step::Host(message));
            }
            if self.closed {
                return self.after_end();
            }
            match self.receiver.recv() {
                Ok(input) => self.accept(input),
                Err(_) => self.closed = true,
            }
        }
    }

    /// After stdin ended, refreshes and dialogs already queued behind the end are still sent.
    /// After a shutdown nothing is sent.
    fn after_end(&mut self) -> Option<Step> {
        if self.shutdown {
            return None;
        }
        while let Ok(input) = self.receiver.try_recv() {
            if matches!(input, Input::Refresh(_) | Input::Dialog(_)) {
                self.accept(input);
            }
        }
        if let Some(view) = self.refreshes.pop() {
            return Some(Step::Refresh(view));
        }
        self.dialogs.pop_front().map(Step::Dialog)
    }

    /// Waits for the next host message, keeping refreshes for later.
    pub(super) fn next_host(&mut self) -> Option<HostMessage> {
        loop {
            if let Some(message) = self.queued.pop_front() {
                return Some(message);
            }
            if self.closed {
                return None;
            }
            match self.receiver.recv() {
                Ok(input) => self.accept(input),
                Err(_) => self.closed = true,
            }
        }
    }

    fn accept(&mut self, input: Input) {
        match input {
            Input::Host(Ok(HostMessage::Cancel { id })) => {
                // Only remember ids that can still be answered, so the set stays bounded.
                let known = self.current == Some(id)
                    || self.queued.iter().any(|queued| {
                        matches!(queued, HostMessage::Request { id: other, .. } if *other == id)
                    });
                if known {
                    self.cancelled.insert(id);
                }
            }
            Input::Host(Ok(HostMessage::Shutdown)) => {
                self.shutdown = true;
                self.closed = true;
                self.queued.clear();
                self.refreshes.clear();
                self.dialogs.clear();
            }
            Input::Host(Ok(message)) => self.queued.push_back(message),
            Input::Host(Err(error)) => {
                self.error = Some(error);
                self.closed = true;
            }
            Input::End => self.closed = true,
            Input::Dialog(dialog) => {
                if self.dialogs.len() >= MAX_DIALOGS {
                    self.dialogs.pop_front();
                }
                self.dialogs.push_back(dialog);
            }
            Input::Refresh(view) => {
                if !self.refreshes.contains(&view) && self.refreshes.len() < MAX_REFRESHES {
                    self.refreshes.push(view);
                }
            }
        }
    }
}
