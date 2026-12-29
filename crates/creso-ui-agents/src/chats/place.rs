//! What is known besides the chats, on the computer a project is on: agent CLIs, accounts, and
//! models.

use std::path::Path;

use creso_agents::thinking::ThinkingChoice;
use creso_agents::{AgentProfilesConfig, ConfigOption, ProviderId};
use creso_chats_client::away;
use creso_chats_client::clis::Clis;
use creso_chats_client::copy::{Accounts, ChatsCopy};
use creso_chats_client::models::ModelMenu;
use creso_chats_client::protocol::{Command, CreditsInfo};
use creso_kit::App;
use creso_ui_shared::agent_profiles::SharedAgentProfiles;

/// The computer a project is on.
#[derive(Clone, Copy)]
pub struct Place<'a> {
    copy: Option<&'a ChatsCopy>,
    accounts: Option<&'a Accounts>,
    profiles: Option<&'a AgentProfilesConfig>,
}

impl std::fmt::Debug for Place<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Place").finish_non_exhaustive()
    }
}

/// The computer the project at `path` is on.
#[must_use]
pub fn at<'a>(path: &Path, cx: &'a App) -> Place<'a> {
    let Some(id) = away::computer(path) else {
        return here(cx);
    };
    let about = crate::away::computer_of(path, cx).and_then(|computer| computer.about.as_ref());
    Place {
        copy: crate::away::copy(id, cx),
        accounts: crate::away::accounts(id, cx),
        profiles: about.map(|about| &*about.profiles),
    }
}

/// This computer.
pub(super) fn here(cx: &App) -> Place<'_> {
    let profiles = cx.try_global::<SharedAgentProfiles>();
    Place {
        copy: super::copy(cx),
        accounts: super::accounts(cx),
        profiles: profiles.map(|shared| &shared.config),
    }
}

impl<'a> Place<'a> {
    /// Its accounts and preferences.
    #[must_use]
    pub const fn profiles(self) -> Option<&'a AgentProfilesConfig> {
        self.profiles
    }

    /// Its agent CLIs.
    #[must_use]
    pub fn clis(self) -> Option<&'a Clis> {
        self.accounts.map(Accounts::clis)
    }

    #[must_use]
    pub fn is_installed(self, provider: ProviderId) -> bool {
        self.clis().is_some_and(|clis| clis.is_installed(provider))
    }

    /// Whether an API key is stored, or `None` while that was not read.
    #[must_use]
    pub fn key_stored(self) -> Option<bool> {
        self.accounts?.key_stored()
    }

    /// What is known about the reset credits of an account.
    #[must_use]
    pub fn credits(self, profile_id: &str) -> Option<&'a CreditsInfo> {
        self.accounts?.credits(profile_id)
    }

    /// `true` while the models of `provider` are being read.
    #[must_use]
    pub fn models_loading(self, provider: ProviderId) -> bool {
        self.accounts
            .is_some_and(|accounts| accounts.models_loading(provider))
    }

    /// The models of `provider` that are known.
    #[must_use]
    pub fn model_menu(self, provider: ProviderId) -> ModelMenu {
        self.copy.map_or_else(
            || ChatsCopy::default().model_menu(provider, self.profiles),
            |copy| copy.model_menu(provider, self.profiles),
        )
    }

    /// Thought options `provider` reported for `model` (`None` = default model).
    #[must_use]
    pub fn thought_options(self, provider: ProviderId, model: Option<&str>) -> Vec<ConfigOption> {
        self.copy
            .map_or_default(|copy| copy.thought_options(provider, model))
    }

    /// Thinking levels for a menu of `provider` with `model`.
    #[must_use]
    pub fn thinking_menu(self, provider: ProviderId, model: Option<&str>) -> Vec<ThinkingChoice> {
        self.copy
            .map_or_default(|copy| copy.thinking_menu(provider, model))
    }
}

/// Reads the models of `provider` on the computer of the project at `path`, if needed, and calls
/// `then` once they are here or cannot be read, but never inside this call.
pub fn when_models_settled_at(
    path: &Path,
    provider: ProviderId,
    cx: &mut App,
    then: impl FnOnce(&mut App) + 'static,
) {
    let command = Command::LoadModels { provider };
    super::ask_at(away::computer(path), command, cx, |_, cx| then(cx));
}

/// Reads the models of `provider` on the computer of the project at `path`, if needed.
pub fn load_models_at(path: &Path, provider: ProviderId, cx: &mut App) {
    if away::is_away(path) {
        when_models_settled_at(path, provider, cx, |_| {});
    } else {
        super::load_models(provider, cx);
    }
}
