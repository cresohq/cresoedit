//! Native dialogs and progress for extensions: pick lists and forms as modals, notifications
//! with buttons as corner toasts, and session progress in the status bar.
//!
//! The entities here know nothing about the workspace; `workspace::extensions::dialogs` decides
//! where a dialog goes and routes answers back to the extension.

mod model;
mod render;
mod toast;
mod view;

use std::sync::{Arc, Weak};

use creso_extension_api::dialog::Answer;
use creso_extensions::session::{Prompt, PromptSink, SessionKey, SessionRegistry};

pub use model::{Arrival, OpenModal, Origin, ProgressItem, ProgressList, arrival};
pub(crate) use model::{Entry, initial_entry, submit};
pub use toast::ExtensionToast;
pub use view::{Close, DialogView, Modal};

/// Progress updates are dropped beyond this many waiting messages. Dialogs and the ends of
/// requests and sessions are always kept, so every dialog gets its answer and no progress item
/// stays behind.
const MAX_QUEUED_PROMPTS: usize = 256;

/// What reaches the window from sessions and dialogs.
#[derive(Debug)]
pub enum Message {
    Prompt {
        registry: Weak<SessionRegistry>,
        key: SessionKey,
        prompt: Prompt,
    },
    Answer {
        origin: Origin,
        answer: Answer,
    },
}

pub type Messages = async_channel::Sender<Message>;

/// A sink that forwards the prompts of every session of `registry` to `messages`. Holds the
/// registry weakly, because the registry owns the sink.
pub fn prompt_sink(registry: &Arc<SessionRegistry>, messages: Messages) -> PromptSink {
    let registry = Arc::downgrade(registry);
    PromptSink::new(move |key, prompt| {
        if matches!(prompt, Prompt::Progress(_)) && messages.len() >= MAX_QUEUED_PROMPTS {
            return;
        }
        let _ = messages.try_send(Message::Prompt {
            registry: registry.clone(),
            key: key.clone(),
            prompt,
        });
    })
}
