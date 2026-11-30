//! Helpers for lightweight oneshot agent turns (commit messages, titles).

use crate::{ModelInfo, ProviderId};

/// Known fast Codex model used by chat-title generation.
pub const CODEX_FAST_MODEL: &str = "gpt-5.6-luna";

const FAST_MODEL_HINTS: &[&str] = &[
    "luna", "haiku", "flash", "mini", "nano", "lite", "small", "fast",
];

/// Picks the lightest available model for a text-only oneshot turn.
///
/// Prefers provider-specific known-fast IDs, then any listed model whose id or
/// display name contains a fast-model hint. Returns `None` when the list is empty.
pub fn pick_fast_oneshot_model(provider: ProviderId, models: &[ModelInfo]) -> Option<String> {
    if models.is_empty() {
        return match provider {
            ProviderId::Codex => Some(String::from(CODEX_FAST_MODEL)),
            _ => None,
        };
    }

    if provider == ProviderId::Codex
        && let Some(model) = models.iter().find(|model| model.id == CODEX_FAST_MODEL)
    {
        return Some(model.id.clone());
    }

    models
        .iter()
        .find(|model| is_fast_model_label(&model.id) || is_fast_model_label(&model.display_name))
        .or_else(|| models.iter().find(|model| model.is_default))
        .or_else(|| models.first())
        .map(|model| model.id.clone())
}

/// Returns `true` when `label` looks like a lightweight / fast model name.
pub fn is_fast_model_label(label: &str) -> bool {
    let lower = label.to_ascii_lowercase();
    FAST_MODEL_HINTS.iter().any(|hint| lower.contains(hint))
}

/// Forces low reasoning effort keys used across Codex and ACP providers.
pub fn oneshot_low_effort_config(
    mut config: std::collections::BTreeMap<String, String>,
) -> std::collections::BTreeMap<String, String> {
    config.insert(String::from("reasoning_effort"), String::from("low"));
    config.insert(String::from("thought_level"), String::from("low"));
    config.insert(String::from("effort"), String::from("low"));
    config.insert(String::from("thinking"), String::from("low"));
    config
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(id: &str, display: &str, is_default: bool) -> ModelInfo {
        ModelInfo {
            id: String::from(id),
            display_name: String::from(display),
            description: None,
            is_default,
        }
    }

    #[test]
    fn prefers_codex_luna_when_listed() {
        let models = vec![
            model("gpt-5.4", "GPT-5.4", true),
            model(CODEX_FAST_MODEL, "Luna", false),
        ];
        assert_eq!(
            pick_fast_oneshot_model(ProviderId::Codex, &models).as_deref(),
            Some(CODEX_FAST_MODEL)
        );
    }

    #[test]
    fn falls_back_to_hint_match_for_acp_providers() {
        let models = vec![
            model("claude-opus", "Claude Opus", true),
            model("claude-haiku-4-5", "Claude Haiku", false),
        ];
        assert_eq!(
            pick_fast_oneshot_model(ProviderId::Claude, &models).as_deref(),
            Some("claude-haiku-4-5")
        );
    }

    #[test]
    fn empty_codex_list_returns_luna_hint() {
        assert_eq!(
            pick_fast_oneshot_model(ProviderId::Codex, &[]).as_deref(),
            Some(CODEX_FAST_MODEL)
        );
        assert_eq!(pick_fast_oneshot_model(ProviderId::Claude, &[]), None);
    }

    #[test]
    fn low_effort_config_overrides_existing_values() {
        let mut config = std::collections::BTreeMap::new();
        config.insert(String::from("reasoning_effort"), String::from("high"));
        let forced = oneshot_low_effort_config(config);
        assert_eq!(
            forced.get("reasoning_effort").map(String::as_str),
            Some("low")
        );
        assert_eq!(forced.get("effort").map(String::as_str), Some("low"));
    }
}
