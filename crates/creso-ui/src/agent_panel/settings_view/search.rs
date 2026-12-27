//! Settings search matching for the provider cards of `Settings → Providers`.

use creso_agents::{ALL_PROVIDERS, ProviderId};

use crate::settings_modal::section::{
    SettingsSection, settings_names_match, settings_query_matches,
};

pub(super) const CODEX_NETWORK_LABEL: creso_i18n::Key =
    tr_key!("agents.settings_view.codex_network_access");
const CODEX_NETWORK_KEYWORDS: &[&str] = &["network", "sandbox", "github", "git push", "crates.io"];
pub(super) const PROVIDERS_KEYWORDS: &[&str] =
    &["agent CLI", "install CLI", "update CLI", "AI CLI"];
const ACCOUNT_KEYWORDS: &[&str] = &[
    "accounts",
    "login",
    "sign in",
    "sign-in",
    "binary",
    "update command",
];
const CLAUDE_KEYWORDS: &[&str] = &["api key", "api_key", "anthropic", "claude api key"];
const CODEX_RESET_KEYWORDS: &[&str] = &["reset limit", "usage limit", "resets", "reset credit"];

/// Whether the settings search `query` shows at least one provider card (with its CLI status).
pub(crate) fn agent_provider_cards_visible(query: &str) -> bool {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return false;
    }
    let section = SettingsSection::new(
        tr_key!("agents.settings_view.providers"),
        &query,
        PROVIDERS_KEYWORDS,
    );
    let provider_query = section.query();
    ALL_PROVIDERS
        .into_iter()
        .any(|provider| provider_card_matches(provider_query, provider))
}

/// Only read the credential store for searches that reveal the Claude Code details.
pub(crate) fn claude_settings_visible(query: &str) -> bool {
    let query = query.trim().to_lowercase();
    let section = SettingsSection::new(
        tr_key!("agents.settings_view.providers"),
        &query,
        PROVIDERS_KEYWORDS,
    );
    !section.query().is_empty() && provider_card_matches(section.query(), ProviderId::Claude)
}

/// Only read the Codex accounts' reset credits for searches that open the Codex card.
pub(crate) fn codex_accounts_visible(query: &str) -> bool {
    let query = query.trim().to_lowercase();
    let section = SettingsSection::new(
        tr_key!("agents.settings_view.providers"),
        &query,
        PROVIDERS_KEYWORDS,
    );
    !section.query().is_empty() && provider_card_matches(section.query(), ProviderId::Codex)
}

/// Whether the Providers section's `query` matches `provider`'s card.
pub(super) fn provider_card_matches(query: &str, provider: ProviderId) -> bool {
    settings_query_matches(query, &[provider.display_name(), provider.as_str()])
        || settings_query_matches(query, ACCOUNT_KEYWORDS)
        || (provider == ProviderId::Claude && settings_query_matches(query, CLAUDE_KEYWORDS))
        || (provider == ProviderId::Codex
            && (settings_names_match(query, &[CODEX_NETWORK_LABEL])
                || settings_query_matches(query, CODEX_NETWORK_KEYWORDS)
                || settings_query_matches(query, CODEX_RESET_KEYWORDS)))
}

#[cfg(test)]
mod tests {
    use creso_agents::ProviderId;

    use super::{
        agent_provider_cards_visible, claude_settings_visible, codex_accounts_visible,
        provider_card_matches,
    };

    #[test]
    fn provider_cards_show_for_matching_searches_only() {
        assert!(agent_provider_cards_visible("providers"));
        assert!(!agent_provider_cards_visible("agents"));
        assert!(agent_provider_cards_visible("  Cursor "));
        assert!(agent_provider_cards_visible("install cli"));
        assert!(agent_provider_cards_visible("sandbox"));
        assert!(!agent_provider_cards_visible(""));
        assert!(!agent_provider_cards_visible("font size"));
    }

    #[test]
    fn claude_form_is_only_needed_for_matching_details() {
        for query in ["Claude", " API key ", "anthropic", "accounts", "sign in"] {
            assert!(agent_provider_cards_visible(query));
            assert!(claude_settings_visible(query));
        }
        for query in ["", "agents", "providers", "agent cli", "sandbox", "codex"] {
            assert!(!claude_settings_visible(query));
        }
        assert!(!provider_card_matches("api key", ProviderId::Codex));
    }

    #[test]
    fn codex_card_also_matches_network_access() {
        assert!(provider_card_matches("network", ProviderId::Codex));
        assert!(!provider_card_matches("network", ProviderId::Claude));
        assert!(provider_card_matches("", ProviderId::Claude));
    }

    #[test]
    fn codex_credits_are_read_only_for_searches_that_open_its_card() {
        for query in ["codex", "Reset limit", "accounts", "sandbox"] {
            assert!(codex_accounts_visible(query), "{query}");
        }
        for query in ["", "providers", "agent cli", "claude", "font size"] {
            assert!(!codex_accounts_visible(query), "{query}");
        }
        assert!(!provider_card_matches("reset limit", ProviderId::Claude));
    }
}
