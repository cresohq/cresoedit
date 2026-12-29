//! The transcript of a chat, which knows what kind of change happened to it.

use std::ops::{Deref, DerefMut};
use std::sync::Arc;

use creso_agents::ChatMessage;

use crate::revision::Revision;

/// The messages of a chat. Text that streams in goes through [`Self::append_text`] and
/// [`Self::append_thinking`]; any other write access counts as a change of anything but that text.
#[derive(Debug, Default)]
pub struct MessageLog {
    list: Vec<Arc<ChatMessage>>,
    revision: Revision,
}

impl MessageLog {
    /// A number that changes whenever something but the end of a text may have changed.
    pub const fn revision(&self) -> Revision {
        self.revision
    }

    /// Adds `delta` to the text of the last message.
    pub fn append_text(&mut self, delta: &str) {
        if let Some(last) = self.writing() {
            last.text.push_str(delta);
        }
    }

    /// Adds `delta` to the thinking of the last message.
    pub fn append_thinking(&mut self, delta: &str) {
        if let Some(last) = self.writing() {
            last.thinking.push_str(delta);
        }
    }

    /// The last message to write on. Only one that is still being written may grow unnoticed.
    fn writing(&mut self) -> Option<&mut ChatMessage> {
        let last = self.list.last_mut()?;
        if !last.is_streaming {
            self.revision = Revision::next();
        }
        Some(Arc::make_mut(last))
    }
}

impl From<Vec<Arc<ChatMessage>>> for MessageLog {
    fn from(list: Vec<Arc<ChatMessage>>) -> Self {
        Self {
            list,
            revision: Revision::next(),
        }
    }
}

impl Deref for MessageLog {
    type Target = Vec<Arc<ChatMessage>>;

    fn deref(&self) -> &Self::Target {
        &self.list
    }
}

impl DerefMut for MessageLog {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.revision = Revision::next();
        &mut self.list
    }
}

impl<'a> IntoIterator for &'a MessageLog {
    type Item = &'a Arc<ChatMessage>;
    type IntoIter = std::slice::Iter<'a, Arc<ChatMessage>>;

    fn into_iter(self) -> Self::IntoIter {
        self.list.iter()
    }
}
