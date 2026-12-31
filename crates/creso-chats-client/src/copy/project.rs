//! One project as a client knows it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use creso_agents::{
    AgentCommand, AgentProfilesConfig, AgentRunState, ApprovalMode, ArchivedChat, ProviderId,
    WAKEUP_GRACE,
};

use super::{ChatCopy, ChatKey};
use crate::chat::ChatInfo;
use crate::project::{AgentWork, HiddenWork, StatusCounts, StoreLoadState};
use crate::protocol::RestoringChat;
use crate::store::{StoreError, StoreProblem};

/// The chats of one project.
#[derive(Debug, Clone, Default)]
pub struct ProjectCopy {
    pub root_path: PathBuf,
    pub load_state: StoreLoadState,
    /// Why the saved chats could not be loaded.
    pub load_error: Option<StoreError>,
    /// What the user has to hear about the saved chats.
    pub problems: Arc<[StoreProblem]>,
    /// The chats in the order they were opened, oldest first.
    pub chats: Vec<ChatCopy>,
    pub(super) hidden: HiddenWork,
    pub restoring: Vec<RestoringChat>,
    pub archive: Arc<[ArchivedChat]>,
    pub(super) commands: BTreeMap<ProviderId, Arc<[AgentCommand]>>,
    pub folder_exists: bool,
    /// How its chats answer what their agents ask, unless they have a mode of their own. `None`
    /// before the logic said so.
    pub approval: Option<ApprovalMode>,
}

impl ProjectCopy {
    /// A project nothing is known about yet.
    #[must_use]
    pub fn new(root_path: PathBuf) -> Self {
        Self {
            root_path,
            folder_exists: true,
            ..Self::default()
        }
    }

    #[must_use]
    pub fn chat(&self, key: ChatKey) -> Option<&ChatCopy> {
        self.chats.iter().find(|chat| chat.chat_key == key)
    }

    pub(super) fn chat_mut(&mut self, key: ChatKey) -> Option<&mut ChatCopy> {
        self.chats.iter_mut().find(|chat| chat.chat_key == key)
    }

    #[must_use]
    pub fn chat_by_id(&self, chat_id: &str) -> Option<&ChatCopy> {
        self.chats.iter().find(|chat| chat.chat_id == chat_id)
    }

    /// The chats of the enabled providers.
    pub fn visible_chats<'a>(
        &'a self,
        profiles: &AgentProfilesConfig,
    ) -> impl DoubleEndedIterator<Item = &'a ChatCopy> {
        self.chats
            .iter()
            .filter(move |chat| profiles.is_provider_enabled(chat.provider))
    }

    /// The archived chats of the enabled providers, plus chats imported from external tools.
    pub fn visible_archived_chats<'a>(
        &'a self,
        profiles: &'a AgentProfilesConfig,
    ) -> impl Iterator<Item = &'a ArchivedChat> {
        self.archive.iter().filter(move |chat| {
            chat.imported_from.is_some() || profiles.is_provider_enabled(chat.provider)
        })
    }

    /// The newest open chat whose agent runs in `cwd`, else the newest archived one titled
    /// `title` (archived chats do not keep their folder).
    #[must_use]
    pub fn newest_chat_in(
        &self,
        cwd: &Path,
        title: &str,
        profiles: &AgentProfilesConfig,
    ) -> Option<String> {
        if let Some(open) = self.chats.iter().rev().find(|chat| chat.cwd == cwd) {
            return Some(open.chat_id.clone()).filter(|chat_id| !chat_id.is_empty());
        }
        self.visible_archived_chats(profiles)
            .filter(|chat| chat.title == title)
            .max_by_key(|chat| chat.updated_at_secs)
            .map(|chat| chat.id.clone())
    }

    #[must_use]
    pub fn archived_chat(&self, chat_id: &str) -> Option<&ArchivedChat> {
        self.archive.iter().find(|chat| chat.id == chat_id)
    }

    /// The archived chat with this id, while it is being opened.
    #[must_use]
    pub fn restoring_chat(&self, chat_id: &str) -> Option<&RestoringChat> {
        self.restoring.iter().find(|chat| chat.chat_id == chat_id)
    }

    /// Slash commands for a chat: its own list once reported, otherwise the last list a chat of
    /// the same provider reported in this project.
    #[must_use]
    pub fn commands<'a>(&'a self, chat: &'a ChatInfo) -> &'a [AgentCommand] {
        chat.commands
            .as_deref()
            .or_else(|| self.commands.get(&chat.provider).map(AsRef::as_ref))
            .unwrap_or_default()
    }

    /// Counts the chats per status for the status bar badge.
    #[must_use]
    pub fn status_counts(&self, profiles: &AgentProfilesConfig, now: SystemTime) -> StatusCounts {
        let mut counts = self.hidden.counts;
        let waiting = self.hidden.wakeups.iter().filter(|until| **until > now);
        counts.background = counts.background.saturating_add(waiting.count());
        for chat in self.visible_chats(profiles) {
            let count = match chat.run_state {
                AgentRunState::Working | AgentRunState::Connecting => &mut counts.working,
                AgentRunState::WaitingForApproval => &mut counts.approvals,
                AgentRunState::Idle if chat.has_background_work(now) => &mut counts.background,
                AgentRunState::Idle | AgentRunState::Error => continue,
            };
            *count = count.saturating_add(1);
        }
        counts
    }

    /// Whether a turn runs, a request is open, or a chat is being rewound, also in a hidden
    /// session.
    #[must_use]
    pub fn has_active_work(&self) -> bool {
        self.hidden.counts.working > 0
            || self.hidden.counts.approvals > 0
            || self
                .chats
                .iter()
                .any(|chat| chat.run_state.is_busy() || chat.rewinding)
    }

    /// How many hidden sessions go on working when the editor closes.
    #[must_use]
    pub fn hidden_going_on(&self, now: SystemTime) -> usize {
        let wakeups = self.hidden.wakeups.iter().filter(|until| **until > now);
        self.hidden.goes_on + wakeups.count()
    }

    /// The open chats something works in, without the hidden sessions.
    pub fn working_chats(&self, now: SystemTime) -> impl Iterator<Item = &ChatCopy> {
        self.chats.iter().filter(move |chat| {
            chat.run_state.is_busy() || chat.rewinding || chat.has_background_work(now)
        })
    }

    /// Whether letting go of the project would interrupt something, as far as a client can see.
    #[must_use]
    pub fn is_busy(&self, now: SystemTime) -> bool {
        self.load_state == StoreLoadState::Loading
            || !self.restoring.is_empty()
            || self.work(now) != AgentWork::None
    }

    /// The work of the project's chats at `now`.
    #[must_use]
    pub fn work(&self, now: SystemTime) -> AgentWork {
        if self.has_active_work() || self.hidden.counts.background > 0 {
            return AgentWork::Running;
        }
        let hidden = self.hidden.wakeups.iter().copied();
        let hidden = hidden.filter(|until| *until > now).map(AgentWork::Until);
        self.chats
            .iter()
            .map(|chat| {
                if chat.background.is_running() {
                    return AgentWork::Running;
                }
                chat.background
                    .wakeup(now)
                    .and_then(|wakeup| wakeup.at.checked_add(WAKEUP_GRACE))
                    .map_or(AgentWork::None, AgentWork::Until)
            })
            .chain(hidden)
            .max()
            .unwrap_or(AgentWork::None)
    }
}
