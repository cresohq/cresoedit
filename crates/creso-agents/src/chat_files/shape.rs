//! What a chat's conversation consists of, without building the messages.

use std::borrow::Cow;

use serde::Deserialize;
use sha2::{Digest as _, Sha256};

/// Counts and the fingerprint of a conversation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Shape {
    pub(super) messages: usize,
    pub(super) queued: usize,
    pub(super) scheduled: usize,
    /// Whether the messages look like this version knows them. Otherwise the counts are 0.
    pub(super) understood: bool,
    /// Changes when somebody writes or answers, and not when a version saves the same messages with
    /// more fields. Two saved chats with the same one did not go on separately.
    ///
    /// The value is saved. Computing it differently makes every chat that was taken over look as if
    /// it had gone on, so it stays as it is.
    pub(super) conversation: String,
}

#[derive(Deserialize)]
struct Body<'a> {
    #[serde(borrow)]
    messages: Vec<Message<'a>>,
    #[serde(borrow, default)]
    queue: Queue<'a>,
}

#[derive(Deserialize)]
struct Message<'a> {
    #[serde(borrow, default)]
    role: Cow<'a, str>,
    #[serde(borrow, default)]
    text: Cow<'a, str>,
    #[serde(borrow, default)]
    thinking: Cow<'a, str>,
    #[serde(borrow, default)]
    tool_calls: Vec<Call<'a>>,
}

#[derive(Deserialize)]
struct Call<'a> {
    #[serde(borrow, default)]
    call_id: Cow<'a, str>,
}

#[derive(Deserialize, Default)]
struct Queue<'a> {
    #[serde(borrow, default)]
    prompts: Vec<Prompt<'a>>,
    #[serde(borrow, default)]
    scheduled: Vec<Prompt<'a>>,
}

#[derive(Deserialize)]
struct Prompt<'a> {
    #[serde(borrow, default)]
    text: Cow<'a, str>,
}

impl Shape {
    /// Reads the messages and the queue in `body`. A chat of an unknown provider may look
    /// different; its text as a whole is the fingerprint then.
    pub(super) fn of(body: &str) -> Self {
        let mut hash = Sha256::new();
        let Ok(body) = serde_json::from_str::<Body<'_>>(body) else {
            hash.update(body.as_bytes());
            return Self {
                messages: 0,
                queued: 0,
                scheduled: 0,
                understood: false,
                conversation: hex::encode(hash.finalize()),
            };
        };
        // With its length, so that no two different lists of texts give the same bytes.
        let mut add = |text: &str| {
            hash.update((text.len() as u64).to_le_bytes());
            hash.update(text.as_bytes());
        };
        for message in &body.messages {
            add("message");
            add(&message.role);
            add(&message.text);
            add(&message.thinking);
            for call in &message.tool_calls {
                add("call");
                add(&call.call_id);
            }
        }
        for (kind, prompts) in [
            ("queued", &body.queue.prompts),
            ("scheduled", &body.queue.scheduled),
        ] {
            for prompt in prompts {
                add(kind);
                add(&prompt.text);
            }
        }
        Self {
            messages: body.messages.len(),
            queued: body.queue.prompts.len(),
            scheduled: body.queue.scheduled.len(),
            understood: true,
            conversation: hex::encode(hash.finalize()),
        }
    }
}
