//! The accounts and providers a chat's controls offer in the Remote Companion, matching the
//! desktop account menu and provider menu.

use std::collections::BTreeMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::Hash;
use std::time::SystemTime;

use creso_agents::{AgentProfilesConfig, CliStatus, ProviderId};
use creso_remote::{AccountOptionDto, ApiKeyChoiceDto, ChatSwitchOptionsDto, ProviderChoiceDto};

use crate::agent_panel::AgentSessionState;
use crate::agent_panel::account_menu::{ApiKeyMenu, chat_api_key_mode, profile_chip_label};

/// Host state the switch options depend on besides the chat itself.
#[derive(Debug, Clone, Copy)]
pub struct SwitchContext<'a> {
    /// Account profiles and enabled providers.
    pub profiles: &'a AgentProfilesConfig,
    /// Detected provider CLIs.
    pub cli_statuses: &'a BTreeMap<ProviderId, CliStatus>,
    /// Whether an API key is stored for Claude Code (`None` until read).
    pub api_key_stored: Option<bool>,
    /// The time the snapshot is taken at. Not part of the host state that [`Self::hash`] covers.
    pub now: SystemTime,
}

impl SwitchContext<'_> {
    fn installed(&self, provider: ProviderId) -> bool {
        self.cli_statuses
            .get(&provider)
            .is_some_and(CliStatus::is_installed)
    }

    /// Hashes the host state the options of every chat depend on.
    pub(super) fn hash(&self, hasher: &mut DefaultHasher) {
        self.api_key_stored.hash(hasher);
        for provider in self.profiles.enabled_providers() {
            provider.hash(hasher);
            self.installed(provider).hash(hasher);
            self.profiles.has_profile_choice(provider).hash(hasher);
            for profile in self.profiles.profiles_for(provider) {
                profile.id.hash(hasher);
                profile.label.hash(hasher);
                profile.account_hint.hash(hasher);
                profile.use_api_key.hash(hasher);
            }
        }
    }
}

/// What `session`'s account and provider controls offer.
#[must_use]
pub fn chat_switch_options(
    session: &AgentSessionState,
    context: SwitchContext<'_>,
) -> ChatSwitchOptionsDto {
    let profiles = context.profiles;
    let provider = session.provider;
    let accounts = if profiles.has_profile_choice(provider) {
        profiles
            .profiles_for(provider)
            .into_iter()
            .map(|profile| AccountOptionDto {
                id: profile.id.clone(),
                label: profile_chip_label(&profile.label, profile.account_hint.as_deref()),
                current: session.profile_id.as_deref() == Some(profile.id.as_str()),
            })
            .collect()
    } else {
        Vec::new()
    };
    let api_key = chat_api_key_mode(session, profiles).map(|uses_api_key| {
        let menu = ApiKeyMenu::new(uses_api_key, context.api_key_stored);
        ApiKeyChoiceDto {
            uses_api_key,
            key_available: menu.key_enabled,
            key_label: menu.key_label.to_owned(),
        }
    });
    let providers = profiles
        .enabled_providers()
        .filter(|&other| other != provider && context.installed(other))
        .map(|other| ProviderChoiceDto {
            provider: other,
            label: other.display_name().to_owned(),
        })
        .collect();
    ChatSwitchOptionsDto {
        accounts,
        api_key,
        providers,
        can_switch: session.can_switch_provider(),
    }
}

/// Hashes the chat state its switch options depend on.
pub(super) fn hash_session_switch_state(session: &AgentSessionState, hasher: &mut DefaultHasher) {
    session.profile_id.hash(hasher);
    session.api_key_choice.hash(hasher);
    session.can_switch_provider().hash(hasher);
}

#[cfg(test)]
mod tests;
