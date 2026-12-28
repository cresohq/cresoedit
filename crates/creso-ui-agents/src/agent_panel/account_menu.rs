//! What a chat's account menu offers, shared by the desktop menu and the Remote Companion.
//!
//! The menu lists the accounts of the chat's provider, and for Claude Code accounts the choice
//! between the account's sign-in and the stored API key. Whether a key is stored is cached in
//! [`StoredApiKeyStatus`]: menus read the cache and never the credential store, which is only
//! read off the UI thread.

use std::path::Path;

use creso_agents::{AccountProfile, AgentProfilesConfig};
use creso_kit::{App, Global};
use creso_ssh::RemotePath;

use super::AgentSessionState;

/// Whether an API key is stored for Claude Code, as last read; `None` until read.
#[derive(Debug, Default)]
pub struct StoredApiKeyStatus(Option<bool>);

impl Global for StoredApiKeyStatus {}

impl StoredApiKeyStatus {
    /// The last read result, or `None` when the store was not read yet.
    #[must_use]
    pub fn get(cx: &App) -> Option<bool> {
        cx.try_global::<Self>().and_then(|status| status.0)
    }

    /// Records the result of a read or write of the stored key. Leaves the global untouched
    /// when nothing changed.
    pub fn record(stored: bool, cx: &mut App) {
        if Self::get(cx) != Some(stored) {
            cx.set_global(Self(Some(stored)));
        }
    }
}

/// The "Use API key" part of a chat's account menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ApiKeyMenu {
    /// The chat runs on the stored key.
    pub uses_api_key: bool,
    /// The key item can be picked (a key is stored or not known to be missing).
    pub key_enabled: bool,
    /// Label of the key item.
    pub key_label: &'static str,
}

impl ApiKeyMenu {
    /// The menu for a chat that `uses_api_key` while a key is `stored` (`None`: not read yet).
    #[must_use]
    pub fn new(uses_api_key: bool, stored: Option<bool>) -> Self {
        let missing = matches!(stored, Some(false));
        Self {
            uses_api_key,
            key_enabled: !missing,
            key_label: if missing {
                tr!("agents.account_menu.api_key_none_stored")
            } else {
                tr!("agents.shared.api_key")
            },
        }
    }
}

/// Whether a chat on `profile` in `cwd` can pick the stored API key: a Claude Code account
/// other than Ollama, running on this machine (SSH hosts keep their own sign-in).
#[must_use]
pub fn offers_api_key(profile: &AccountProfile, cwd: &Path) -> bool {
    profile.supports_api_key() && RemotePath::parse(cwd).is_none()
}

/// Whether `session` runs on the stored API key, or `None` when its account cannot.
#[must_use]
pub fn chat_api_key_mode(
    session: &AgentSessionState,
    profiles: &AgentProfilesConfig,
) -> Option<bool> {
    let profile = session
        .profile_id
        .as_deref()
        .and_then(|id| profiles.profile_by_id(id))?;
    let cwd = session
        .target
        .as_ref()
        .and_then(|target| target.location().ok())
        .unwrap_or(&session.cwd);
    offers_api_key(profile, cwd).then(|| session.uses_api_key(profile))
}

/// Label for an account in chat chrome: prefer a set profile name over the email hint.
#[must_use]
pub fn profile_chip_label(profile_label: &str, account_hint: Option<&str>) -> String {
    let label = profile_label.trim();
    if label.is_empty() {
        account_hint
            .map(str::trim)
            .filter(|hint| !hint.is_empty())
            .unwrap_or_else(|| tr!("agents.shared.account"))
            .to_owned()
    } else {
        label.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::{ApiKeyMenu, profile_chip_label};

    #[test]
    fn a_missing_key_cannot_be_picked_but_an_unknown_one_can() {
        let missing = ApiKeyMenu::new(false, Some(false));
        assert!(!missing.key_enabled);
        assert_eq!(missing.key_label, "API key (none stored)");
        for stored in [None, Some(true)] {
            let menu = ApiKeyMenu::new(false, stored);
            assert!(menu.key_enabled);
            assert_eq!(menu.key_label, "API key");
        }
        assert!(ApiKeyMenu::new(true, Some(false)).uses_api_key);
    }

    #[test]
    fn chip_label_prefers_the_profile_name() {
        assert_eq!(profile_chip_label(" Work ", Some("a@b.c")), "Work");
        assert_eq!(profile_chip_label("", Some(" a@b.c ")), "a@b.c");
        assert_eq!(profile_chip_label(" ", None), "Account");
    }
}
