//! One chat as a client knows it.

use std::ops::{Deref, DerefMut};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use creso_agents::{AgentPlan, ArchivedChat, ChatMessage, StoredChat, collect_chat_edited_files};

use crate::chat::{Activity, ChatInfo, Step};
use crate::protocol::ChatAction;
use crate::target::TargetInfo;

/// Names a chat inside this client, also before the logic gave it an id. It is never sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ChatKey(u64);

impl ChatKey {
    /// The archived chat shown for reading.
    pub const PREVIEW: Self = Self(u64::MAX);

    /// The key with this number. Real chats get theirs from [`super::ChatsCopy`].
    #[must_use]
    pub const fn new(number: u64) -> Self {
        Self(number)
    }

    /// The number, for the ids of elements.
    #[must_use]
    pub const fn number(self) -> u64 {
        self.0
    }
}

impl std::fmt::Display for ChatKey {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(formatter)
    }
}

/// One chat as a client knows it. What is known besides the transcript ([`ChatInfo`]) is reached
/// like own fields.
#[derive(Debug, Clone)]
pub struct ChatCopy {
    pub chat_key: ChatKey,
    /// What is shown: the confirmed state with what the user just did on top.
    pub(super) info: ChatInfo,
    /// The confirmed state, while something is on top of it.
    pub(super) confirmed: Option<Box<ChatInfo>>,
    /// The transcript, for a chat this client reads. Otherwise empty.
    pub messages: Vec<Arc<ChatMessage>>,
    /// How many messages at the end are not confirmed yet.
    pub(super) unconfirmed: usize,
    pub(super) message_count: usize,
    pub(super) step: Step,
    /// The transcript is here.
    pub(super) is_read: bool,
    /// It got its id with the batch that is being taken over.
    pub(super) is_fresh: bool,
    /// Waits for its id: what to do once it has one.
    pub(super) held: Vec<(u64, ChatAction)>,
}

impl Deref for ChatCopy {
    type Target = ChatInfo;

    fn deref(&self) -> &ChatInfo {
        &self.info
    }
}

/// For the code that fills a copy: tests, previews, and the copy itself.
impl DerefMut for ChatCopy {
    fn deref_mut(&mut self) -> &mut ChatInfo {
        &mut self.info
    }
}

impl ChatCopy {
    /// A chat without a transcript.
    #[must_use]
    pub fn new(chat_key: ChatKey, info: ChatInfo) -> Self {
        Self {
            chat_key,
            info,
            confirmed: None,
            messages: Vec::new(),
            unconfirmed: 0,
            message_count: 0,
            step: Step::default(),
            is_read: false,
            is_fresh: false,
            held: Vec::new(),
        }
    }

    /// An archived chat shown for reading.
    #[must_use]
    pub fn preview(stored: StoredChat) -> Self {
        let info = ChatInfo {
            target: stored.target.map(TargetInfo::ended),
            profile_id: stored.profile_id,
            profile_label: stored.profile_label,
            account_label: stored.account_label,
            api_key_choice: stored.use_api_key,
            remote_session_id: stored.remote_session_id,
            title_locked: stored.title_locked,
            marked: stored.marked,
            selected_model: stored.model_id,
            usage: stored.usage,
            opened_at_ms: stored.opened_at_ms,
            ..ChatInfo::new(stored.id, stored.cwd, stored.provider, stored.title)
        };
        Self {
            message_count: stored.messages.len(),
            messages: creso_agents::delegation::settle_interrupted_runs(stored.messages),
            is_read: true,
            ..Self::new(ChatKey::PREVIEW, info)
        }
    }

    /// An archived chat of another computer shown for reading, with what is known here about it.
    #[must_use]
    pub fn archived(entry: ArchivedChat, messages: Vec<Arc<ChatMessage>>) -> Self {
        let info = ChatInfo {
            profile_label: entry.profile_label,
            title_locked: entry.title_locked,
            selected_model: entry.model_id,
            ..ChatInfo::new(entry.id, PathBuf::new(), entry.provider, entry.title)
        };
        Self {
            message_count: messages.len(),
            messages: creso_agents::delegation::settle_interrupted_runs(messages),
            is_read: true,
            ..Self::new(ChatKey::PREVIEW, info)
        }
    }

    /// Whether the transcript is here.
    #[must_use]
    pub const fn is_read(&self) -> bool {
        self.is_read
    }

    /// The transcript as far as the logic confirmed it: what is in it stays.
    #[must_use]
    pub fn confirmed_messages(&self) -> &[Arc<ChatMessage>] {
        let count = self.messages.len().saturating_sub(self.unconfirmed);
        self.messages.get(..count).unwrap_or_default()
    }

    /// How many messages the chat has, also when they are not here.
    #[must_use]
    pub const fn message_count(&self) -> usize {
        if self.is_read {
            self.messages.len()
        } else {
            self.message_count.saturating_add(self.unconfirmed)
        }
    }

    /// An archived chat shown for reading: it offers no actions that change the chat.
    #[must_use]
    pub fn is_read_only(&self) -> bool {
        self.chat_key == ChatKey::PREVIEW
    }

    /// What the chat does right now.
    #[must_use]
    pub fn activity(&self, now: SystemTime) -> Activity<'_> {
        self.info.activity(&self.step, now)
    }

    /// True when the session has no conversation content yet (misclick / abandoned empty tab).
    #[must_use]
    pub fn is_unused(&self) -> bool {
        self.message_count() == 0 && !self.has_waiting_content()
    }

    /// True when a user message in this Codex session has a valid checkpoint for rewinding.
    #[must_use]
    pub fn can_rewind(&self, message: &ChatMessage) -> bool {
        !self.is_read_only() && self.info.can_rewind(message)
    }

    /// The text of message `id`.
    #[must_use]
    pub fn message_text(&self, id: u64) -> Option<&str> {
        self.messages
            .iter()
            .find(|message| message.id == id)
            .map(|message| message.text.as_str())
    }

    /// Looks up a plan by request id (pending first, then message history).
    #[must_use]
    pub fn find_plan(&self, request_id: &str) -> Option<&AgentPlan> {
        let pending = self.pending_plan.as_ref();
        pending
            .filter(|plan| plan.request_id == request_id)
            .or_else(|| {
                let mut plans = self.messages.iter().rev().filter_map(|m| m.plan.as_ref());
                plans.find(|plan| plan.request_id == request_id)
            })
    }

    /// The folder paths in the chat are relative to.
    #[must_use]
    pub fn path_root(&self) -> &Path {
        self.target
            .as_ref()
            .map_or(self.cwd.as_path(), TargetInfo::path_root)
    }

    /// Deduplicated workspace-relative file paths edited during this chat.
    #[must_use]
    pub fn edited_files(&self) -> Vec<PathBuf> {
        collect_chat_edited_files(self.messages.iter().map(Arc::as_ref), self.path_root())
    }
}
