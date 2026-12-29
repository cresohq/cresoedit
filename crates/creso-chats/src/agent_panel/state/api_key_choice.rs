//! A chat's own "Use API key" choice (`AgentSessionState::api_key_choice`): it runs one chat on
//! the stored API key or on its account's sign-in, without changing the profile default that
//! new chats start with.

use creso_agents::AccountProfile;

use super::AgentSessionState;

impl AgentSessionState {
    /// `profile` (this chat's account profile) as this chat runs it.
    #[must_use]
    pub fn chat_profile(&self, profile: &AccountProfile) -> AccountProfile {
        profile.with_api_key_choice(self.api_key_choice)
    }

    /// Whether this chat runs on the stored API key, with `profile` as its account profile.
    #[must_use]
    pub fn uses_api_key(&self, profile: &AccountProfile) -> bool {
        profile.supports_api_key() && self.api_key_choice.unwrap_or(profile.use_api_key)
    }

    /// Whether this chat runs differently from `profile`'s default, so what it learns about its
    /// account must not be written to the profile.
    #[must_use]
    pub fn overrides_api_key(&self, profile: &AccountProfile) -> bool {
        self.uses_api_key(profile) != profile.uses_api_key()
    }

    /// Runs this chat on the stored API key (`true`) or on `profile`'s sign-in. Shows the
    /// account the chat now uses and drops the plan and quota windows of the other one. The
    /// caller reconnects the CLI. Returns whether anything changed.
    pub fn choose_api_key(&mut self, profile: &AccountProfile, use_api_key: bool) -> bool {
        if !profile.supports_api_key() || self.uses_api_key(profile) == use_api_key {
            return false;
        }
        self.api_key_choice = Some(use_api_key);
        self.account_label = self.chat_profile(profile).account_hint;
        self.usage.quota_windows.clear();
        self.usage.plan_label = None;
        true
    }
}

#[cfg(test)]
mod tests;
