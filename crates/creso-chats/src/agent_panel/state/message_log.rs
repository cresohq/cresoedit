//! The transcript of a chat, which knows what kind of change happened to it.

use std::ops::{Deref, DerefMut};
use std::sync::Arc;

use creso_agents::ChatMessage;

/// The messages of a chat. Text that streams in goes through [`Self::append_text`] and
/// [`Self::append_thinking`]; any other write access counts as a change of anything but that text.
#[derive(Debug, Default)]
pub struct MessageLog {
    list: Vec<Arc<ChatMessage>>,
    revision: u64,
}

impl MessageLog {
    /// A number that changes whenever something but the end of a text may have changed.
    pub const fn revision(&self) -> u64 {
        self.revision
    }

    /// Adds `delta` to the text of the last message.
    pub fn append_text(&mut self, delta: &str) {
        if let Some(last) = self.list.last_mut() {
            Arc::make_mut(last).text.push_str(delta);
        }
    }

    /// Adds `delta` to the thinking of the last message.
    pub fn append_thinking(&mut self, delta: &str) {
        if let Some(last) = self.list.last_mut() {
            Arc::make_mut(last).thinking.push_str(delta);
        }
    }
}

impl From<Vec<Arc<ChatMessage>>> for MessageLog {
    fn from(list: Vec<Arc<ChatMessage>>) -> Self {
        Self { list, revision: 0 }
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
        self.revision = self.revision.wrapping_add(1);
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
