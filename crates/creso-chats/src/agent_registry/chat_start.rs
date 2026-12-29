//! What a new chat starts with besides its provider and profile: model and thinking level.

use std::collections::BTreeMap;

use creso_agents::ConfigOption;
use creso_chats_client::protocol::{Env, OwnStart, StartTarget};
use creso_pilot::{PilotThinking, config_with_thinking, resolve_thinking};

/// Model and thinking level chosen for a new chat (`None` = the workspace's preferred ones).
#[derive(Debug, Default)]
pub struct ChatStart {
    pub target: Option<StartTarget>,
    /// Model id to start with.
    pub model: Option<String>,
    /// Thinking level to start with.
    pub thinking: Option<PilotThinking>,
    /// What only this chat starts with.
    pub own: OwnStart,
    /// Environment of its agent besides the one of the project.
    pub environment: Env,
}

/// Start config of a new chat: the workspace's `preferred` config with the chosen `thinking` in
/// place of its thinking level, when the provider (with the `known` thought options its CLI
/// reported) offers that level.
pub(super) fn start_config(
    preferred: BTreeMap<String, String>,
    thinking: Option<&PilotThinking>,
    known: &[ConfigOption],
) -> BTreeMap<String, String> {
    let fitted = resolve_thinking(None, thinking, known);
    config_with_thinking(preferred, fitted.as_ref(), known)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use creso_agents::{ConfigOption, ConfigOptionChoice};
    use creso_pilot::PilotThinking;

    use super::start_config;

    fn effort(values: &[&str]) -> ConfigOption {
        ConfigOption {
            id: "reasoning_effort".into(),
            category: Some("thought_level".into()),
            label: "Effort".into(),
            current_value: String::new(),
            choices: values
                .iter()
                .map(|v| ConfigOptionChoice {
                    value: (*v).into(),
                    label: (*v).into(),
                })
                .collect(),
        }
    }

    fn thinking(value: &str) -> PilotThinking {
        PilotThinking {
            option: "reasoning_effort".into(),
            value: value.into(),
        }
    }

    fn preferred() -> BTreeMap<String, String> {
        BTreeMap::from([("reasoning_effort".to_owned(), "low".to_owned())])
    }

    #[test]
    fn no_choice_keeps_the_preferred_config() {
        assert_eq!(
            start_config(preferred(), None, &[effort(&["low"])]),
            preferred()
        );
    }

    #[test]
    fn offered_level_replaces_the_preferred_one() {
        let config = start_config(
            preferred(),
            Some(&thinking("high")),
            &[effort(&["low", "high"])],
        );
        assert_eq!(
            config.get("reasoning_effort").map(String::as_str),
            Some("high")
        );
        assert_eq!(config.len(), 1);
    }

    #[test]
    fn level_the_provider_lacks_falls_back_to_the_preferred_one() {
        let config = start_config(
            preferred(),
            Some(&thinking("max")),
            &[effort(&["low", "high"])],
        );
        assert_eq!(config, preferred());
    }
}
