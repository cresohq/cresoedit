//! What a client knows about the chats: a copy that views read without waiting for anybody.
//!
//! The copy starts empty and takes over [`Batch`]es in order. What the user just did shows at
//! once: it is applied on top of the confirmed state until the answer arrives, and is gone again
//! when the request was refused.

mod apply;
mod chat;
mod predict;
mod project;
mod requests;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use creso_agents::ProviderId;

pub use apply::{Applied, News, Touched};
pub use chat::{ChatCopy, ChatKey};
pub use project::ProjectCopy;

use crate::clis::Clis;
use crate::models::ModelFetch;
use crate::protocol::{CreditsInfo, ToLogic};
use requests::Requests;

/// Everything a client knows about the chats.
#[derive(Debug, Default)]
pub struct ChatsCopy {
    projects: BTreeMap<PathBuf, ProjectCopy>,
    clis: Arc<Clis>,
    models: BTreeMap<ProviderId, ModelFetch>,
    key_stored: Option<bool>,
    credits: BTreeMap<String, CreditsInfo>,
    /// The number of the last batch.
    received: u64,
    /// A batch is missing: everything until the next first state is ignored.
    lost: bool,
    last_key: u64,
    requests: Requests,
}

impl ChatsCopy {
    /// What has to go to the logic, in order.
    #[must_use]
    pub fn take_outgoing(&mut self) -> Vec<ToLogic> {
        self.requests.take_outgoing()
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

    const fn new_key(&mut self) -> ChatKey {
        self.last_key = self.last_key.saturating_add(1);
        ChatKey::new(self.last_key)
    }
}
