//! What a client knows about the chats: a copy that views read without waiting for anybody.
//!
//! The copy starts empty and takes over every [`Batch`](crate::protocol::Batch) in order. What
//! the user just did shows at once: it is applied on top of the confirmed state until the answer
//! arrives, and is gone again when the request was refused.

mod apply;
mod chat;
mod lost;
mod predict;
mod project;
mod requests;

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use creso_agents::thinking::{ThinkingChoice, thinking_choices};
use creso_agents::{AgentProfilesConfig, ConfigOption, ProviderId};

pub use apply::{Applied, News, Touched};
pub use chat::{ChatCopy, ChatKey};
pub use project::ProjectCopy;

use crate::chat::ChatInfo;
use crate::clis::Clis;
use crate::models::{self, ModelFetch, ModelMenu};
use crate::protocol::{AboutComputer, CreditsInfo, ToLogic};
use requests::Requests;

/// Everything a client knows about the chats.
#[derive(Debug, Default)]
pub struct ChatsCopy {
    projects: BTreeMap<PathBuf, ProjectCopy>,
    accounts: Arc<Accounts>,
    /// The computer that runs the chats, if that is another one.
    computer: Option<Arc<AboutComputer>>,
    /// The number of the last batch.
    received: Cell<u64>,
    /// A batch is missing: everything until the next first state is ignored.
    lost: bool,
    old_keys: apply::OldKeys,
    /// Apart from the rest, because asking for something changes nothing that is shown.
    requests: RefCell<Requests>,
}

/// What a client knows besides the chats. It is shared, so a program can keep it where views that
/// draw no chat read it.
#[derive(Debug, Clone, Default)]
pub struct Accounts {
    clis: Arc<Clis>,
    models: BTreeMap<ProviderId, ModelFetch>,
    key_stored: Option<bool>,
    credits: BTreeMap<String, CreditsInfo>,
}

impl Accounts {
    /// The agent CLIs of the computer.
    #[must_use]
    pub fn clis(&self) -> &Clis {
        &self.clis
    }

    /// What is known about the models of a provider.
    #[must_use]
    pub fn models(&self, provider: ProviderId) -> Option<&ModelFetch> {
        self.models.get(&provider)
    }

    /// `true` while the models of `provider` are being read.
    #[must_use]
    pub fn models_loading(&self, provider: ProviderId) -> bool {
        matches!(self.models(provider), Some(ModelFetch::Loading))
    }

    /// Whether an API key is stored, or `None` while that was not read.
    #[must_use]
    pub const fn key_stored(&self) -> Option<bool> {
        self.key_stored
    }

    /// What is known about the reset credits of an account.
    #[must_use]
    pub fn credits(&self, profile_id: &str) -> Option<&CreditsInfo> {
        self.credits.get(profile_id)
    }
}

impl ChatsCopy {
    /// What has to go to the logic, in order.
    #[must_use]
    pub fn take_outgoing(&self) -> Vec<ToLogic> {
        self.requests.borrow_mut().take_outgoing()
    }

    /// The project at `path`, if its chats are known.
    #[must_use]
    pub fn project(&self, path: &Path) -> Option<&ProjectCopy> {
        self.projects.get(path)
    }

    /// All known projects.
    pub fn projects(&self) -> impl Iterator<Item = (&Path, &ProjectCopy)> {
        self.projects
            .iter()
            .map(|(path, project)| (path.as_path(), project))
    }

    /// The chat with this key, with its project.
    #[must_use]
    pub fn chat(&self, key: ChatKey) -> Option<(&Path, &ChatCopy)> {
        self.projects()
            .find_map(|(path, project)| Some((path, project.chat(key)?)))
    }

    /// The computer that runs the chats, if that is another one and it said so already.
    #[must_use]
    pub const fn computer(&self) -> Option<&Arc<AboutComputer>> {
        self.computer.as_ref()
    }

    /// The number of the last batch, for a connection that goes on after a loss.
    #[must_use]
    pub const fn received(&self) -> u64 {
        self.received.get()
    }

    /// The requests without an answer.
    #[must_use]
    pub fn unanswered(&self) -> Vec<u64> {
        self.requests.borrow().unanswered()
    }

    /// What is known besides the chats.
    #[must_use]
    pub const fn accounts(&self) -> &Arc<Accounts> {
        &self.accounts
    }

    /// All chats of all projects, for what a provider reported in them.
    fn chats(&self) -> impl Iterator<Item = &ChatInfo> {
        self.projects
            .values()
            .flat_map(|project| project.chats.iter().map(|chat| &**chat))
    }

    /// The models of `provider`: those that were read plus those its chats reported.
    #[must_use]
    pub fn model_menu(
        &self,
        provider: ProviderId,
        profiles: Option<&AgentProfilesConfig>,
    ) -> ModelMenu {
        models::model_menu(
            provider,
            self.accounts.models(provider),
            self.chats(),
            profiles,
        )
    }

    /// Thought options `provider` reported for `model` (`None` = default model).
    #[must_use]
    pub fn thought_options(&self, provider: ProviderId, model: Option<&str>) -> Vec<ConfigOption> {
        models::thought_options(
            provider,
            model,
            self.accounts.models(provider),
            self.chats(),
        )
    }

    /// Thinking levels for a menu of `provider` with `model`.
    #[must_use]
    pub fn thinking_menu(&self, provider: ProviderId, model: Option<&str>) -> Vec<ThinkingChoice> {
        thinking_choices(&self.thought_options(provider, model))
    }
}

/// A key no other chat has, in any copy of this program: it shows those of several computers.
fn new_key() -> ChatKey {
    static LAST: AtomicU64 = AtomicU64::new(0);
    ChatKey::new(LAST.fetch_add(1, Ordering::Relaxed).saturating_add(1))
}

#[cfg(test)]
mod tests;
