//! The way back to an HTTP client whose request the desktop carries out.

use async_channel::{Receiver, Sender};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// A waiting HTTP response, carried with the command the desktop runs for it.
#[derive(Debug)]
pub struct Reply<T>(Sender<T>);

impl<T> Reply<T> {
    /// A reply and the receiver of its result. The receiver fails when the reply is dropped
    /// without an answer.
    #[must_use]
    pub fn new() -> (Self, Receiver<T>) {
        let (sender, receiver) = async_channel::bounded(1);
        (Self(sender), receiver)
    }

    /// Returns the result to the client. Later answers are ignored.
    pub fn respond(self, result: T) {
        let _ = self.0.try_send(result);
    }

    /// Applies a change and returns its result. Does nothing when the client no longer waits: it
    /// has already told the user that the change failed.
    pub fn respond_with(self, apply: impl FnOnce() -> T) {
        if !self.0.is_closed() {
            self.respond(apply());
        }
    }
}

/// Another process answers through [`crate::RemoteCommand::answer_there`]: only that somebody
/// waits is sent.
impl<T> Serialize for Reply<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_bool(true)
    }
}

impl<'de, T> Deserialize<'de> for Reply<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        bool::deserialize(deserializer).map(|_| Self::new().0)
    }
}

impl<T> Clone for Reply<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T> PartialEq for Reply<T> {
    fn eq(&self, other: &Self) -> bool {
        self.0.same_channel(&other.0)
    }
}

impl<T> Eq for Reply<T> {}

#[cfg(test)]
mod tests {
    use super::Reply;

    #[test]
    fn reply_reports_once() {
        let (reply, receiver) = Reply::<u8>::new();
        let second = reply.clone();
        assert_eq!(reply, second);
        assert_ne!(reply, Reply::new().0);
        reply.respond(1);
        second.respond(2);
        assert_eq!(receiver.try_recv().ok(), Some(1));
        assert!(receiver.try_recv().is_err());
    }

    #[test]
    fn changes_are_skipped_once_the_client_left() {
        let (reply, receiver) = Reply::<u8>::new();
        drop(receiver);
        let mut applied = false;
        reply.respond_with(|| {
            applied = true;
            1
        });
        assert!(!applied);
    }
}
