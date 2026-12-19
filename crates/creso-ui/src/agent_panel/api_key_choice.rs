//! Choosing between the account's sign-in and the stored API key for one Claude chat, from the
//! chat's account menu. Whether a key is stored is cached in [`StoredApiKeyStatus`]: the menu
//! reads the cache and never the credential store, which is only read off the UI thread when
//! the Claude Code card opens, the key is set or cleared, or a chat picks the key while it is unknown.

use creso_agents::{AccountProfile, AgentError, LocalSessionId};
use creso_ssh::RemotePath;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::{App, Global, WeakEntity};

use crate::workspace::CresoWorkspace;

/// Whether an API key is stored for Claude Code, as last read; `None` until read.
#[derive(Debug, Default)]
pub(crate) struct StoredApiKeyStatus(Option<bool>);

impl Global for StoredApiKeyStatus {}

impl StoredApiKeyStatus {
    pub(super) fn get(cx: &App) -> Option<bool> {
        cx.try_global::<Self>().and_then(|status| status.0)
    }

    /// Records the result of a read or write of the stored key. Leaves the global untouched
    /// when nothing changed.
    pub(super) fn record(stored: bool, cx: &mut App) {
        if Self::get(cx) != Some(stored) {
            cx.set_global(Self(Some(stored)));
        }
    }
}

/// The "Use API key" part of a chat's account menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ApiKeyMenu {
    /// The chat runs on the stored key.
    pub(super) uses_api_key: bool,
    /// The key item can be picked (a key is stored or not known to be missing).
    pub(super) key_enabled: bool,
    pub(super) key_label: &'static str,
}

impl ApiKeyMenu {
    /// The menu for a chat that `uses_api_key` while a key is `stored` (`None`: not read yet).
    pub(super) const fn new(uses_api_key: bool, stored: Option<bool>) -> Self {
        let missing = matches!(stored, Some(false));
        Self {
            uses_api_key,
            key_enabled: !missing,
            key_label: if missing {
                "API key (none stored)"
            } else {
                "API key"
            },
        }
    }
}

/// Whether a chat on `profile` in `cwd` can pick the stored API key: a Claude Code account
/// other than Ollama, running on this machine (SSH hosts keep their own sign-in).
pub(super) fn offers_api_key(profile: &AccountProfile, cwd: &std::path::Path) -> bool {
    profile.supports_api_key() && RemotePath::parse(cwd).is_none()
}

/// What the chat's account chip shows after the profile name.
pub(super) const fn chip_mode_suffix(uses_api_key: bool) -> &'static str {
    if uses_api_key { " · API key" } else { "" }
}

/// Adds "Account sign-in" and "API key" to a chat's account menu.
pub(super) fn add_menu_items(
    mut menu: PopupMenu,
    uses_api_key: bool,
    local_id: LocalSessionId,
    workspace: &WeakEntity<CresoWorkspace>,
    cx: &App,
) -> PopupMenu {
    let model = ApiKeyMenu::new(uses_api_key, StoredApiKeyStatus::get(cx));
    for (label, use_api_key, enabled) in [
        ("Account sign-in", false, true),
        (model.key_label, true, model.key_enabled),
    ] {
        let ws = workspace.clone();
        menu = menu.item(
            PopupMenuItem::new(label)
                .checked(model.uses_api_key == use_api_key)
                .disabled(!enabled)
                .on_click(move |_, _, cx| {
                    let _ = ws.update(cx, |this, cx| {
                        this.choose_chat_api_key(local_id, use_api_key, cx);
                    });
                }),
        );
    }
    menu
}

/// Keeps the cache in step with the settings form, which reads and writes the key itself.
pub(super) fn record_settings_result(result: &Result<bool, AgentError>, cx: &mut App) {
    if let Ok(stored) = result {
        StoredApiKeyStatus::record(*stored, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::{ApiKeyMenu, chip_mode_suffix};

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
    fn the_chip_names_the_key_only_when_the_chat_uses_it() {
        assert_eq!(chip_mode_suffix(true), " · API key");
        assert_eq!(chip_mode_suffix(false), "");
    }
}
