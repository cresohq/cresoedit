//! Settings search matching for the provider cards of `Settings → Agents`.

use creso_agents::{ALL_PROVIDERS, ProviderId};

use crate::settings_modal::section::{SettingsSection, settings_query_matches};

pub(super) const CODEX_NETWORK_LABEL: &str = "Codex network access";
const CODEX_NETWORK_KEYWORDS: &[&str] = &["network", "sandbox", "github", "git push", "crates.io"];
pub(super) const PROVIDERS_KEYWORDS: &[&str] = &[
    "agent CLI",
    "accounts",
    "install CLI",
    "update CLI",
    "AI CLI Agents",
];

/// Whether the settings search `query` shows at least one provider card (with its CLI status).
pub(crate) fn agent_provider_cards_visible(query: &str) -> bool {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return false;
    }
    if settings_query_matches(&query, &["Agents"]) {
        return true;
    }
    let section = SettingsSection::new("Providers", &query, PROVIDERS_KEYWORDS);
    let provider_query = section.query();
    ALL_PROVIDERS
        .into_iter()
        .any(|provider| provider_card_matches(provider_query, provider))
}

/// Whether the Providers section's `query` matches `provider`'s card.
pub(super) fn provider_card_matches(query: &str, provider: ProviderId) -> bool {
    settings_query_matches(query, &[provider.display_name(), provider.as_str()])
        || (provider == ProviderId::Codex
            && (settings_query_matches(query, &[CODEX_NETWORK_LABEL])
                || settings_query_matches(query, CODEX_NETWORK_KEYWORDS)))
}

#[cfg(test)]
mod tests {
    use creso_agents::ProviderId;

    use super::{agent_provider_cards_visible, provider_card_matches};

    #[test]
    fn provider_cards_show_for_matching_searches_only() {
        assert!(agent_provider_cards_visible("agents"));
        assert!(agent_provider_cards_visible("  Cursor "));
        assert!(agent_provider_cards_visible("install cli"));
        assert!(agent_provider_cards_visible("sandbox"));
        assert!(!agent_provider_cards_visible(""));
        assert!(!agent_provider_cards_visible("font size"));
    }

    #[test]
    fn codex_card_also_matches_network_access() {
        assert!(provider_card_matches("network", ProviderId::Codex));
        assert!(!provider_card_matches("network", ProviderId::Claude));
        assert!(provider_card_matches("", ProviderId::Claude));
    }
}
