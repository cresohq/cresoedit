//! Models of the providers, for the pickers.

use creso_agents::thinking::{keep_model_efforts, model_thought_options};
use creso_agents::{AgentProfilesConfig, ConfigOption, ModelInfo, ProbedModels, ProviderId};
use serde::{Deserialize, Serialize};

use crate::chat::ChatInfo;

/// Fetch state of one provider's model list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelFetch {
    Loading,
    Ready(ProbedModels),
    Failed(String),
}

/// What a model menu shows.
#[derive(Debug)]
pub struct ModelMenu {
    pub choices: Vec<ModelChoice>,
    pub loading: bool,
    pub error: Option<String>,
}

/// One selectable model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelChoice {
    /// Model id passed to the provider.
    pub id: String,
    /// Display label.
    pub label: String,
}

/// Models a provider reported in its chats: the model option's choices when there is one,
/// otherwise the plain model list. First label wins; order is kept.
#[must_use]
pub fn model_choices<'a>(
    sources: impl IntoIterator<Item = (&'a [ConfigOption], &'a [ModelInfo])>,
) -> Vec<ModelChoice> {
    let mut out: Vec<ModelChoice> = Vec::new();
    let mut push = |id: &str, label: &str| {
        let id = id.trim();
        if !id.is_empty() && !out.iter().any(|known| known.id == id) {
            let label = if label.trim().is_empty() {
                id
            } else {
                label.trim()
            };
            out.push(ModelChoice {
                id: id.to_owned(),
                label: label.to_owned(),
            });
        }
    };
    for (options, models) in sources {
        match options.iter().find(|opt| opt.is_model_option()) {
            Some(option) => {
                for choice in &option.choices {
                    push(&choice.value, &choice.label);
                }
            }
            None => {
                for model in models {
                    push(&model.id, &model.display_name);
                }
            }
        }
    }
    out
}

/// The models of `provider`: those that were read plus those its `chats` reported.
#[must_use]
pub fn model_menu<'a>(
    provider: ProviderId,
    fetched: Option<&'a ModelFetch>,
    chats: impl Iterator<Item = &'a ChatInfo>,
    profiles: Option<&AgentProfilesConfig>,
) -> ModelMenu {
    let (models, loading, error): (&[ModelInfo], bool, Option<String>) = match fetched {
        Some(ModelFetch::Ready(probed)) => (&probed.models, false, None),
        Some(ModelFetch::Loading) => (&[], true, None),
        Some(ModelFetch::Failed(err)) => (&[], false, Some(err.clone())),
        None => (&[], false, None),
    };
    let chats = chats
        .filter(|chat| chat.provider == provider)
        .filter(|chat| profiles.is_none_or(|p| !p.is_server_profile(chat.profile_id.as_deref())))
        .map(|chat| (chat.config_options.as_slice(), &chat.models[..]));
    ModelMenu {
        choices: model_choices(std::iter::once((&[][..], models)).chain(chats)),
        loading,
        error,
    }
}

/// Thought options `provider` reported for `model` (`None` = default model): from the list that
/// was read and its `chats`. Empty while nothing is known.
#[must_use]
pub fn thought_options<'a>(
    provider: ProviderId,
    model: Option<&str>,
    fetched: Option<&'a ModelFetch>,
    chats: impl Iterator<Item = &'a ChatInfo>,
) -> Vec<ConfigOption> {
    let probed = match fetched {
        Some(ModelFetch::Ready(probed)) => Some(probed),
        Some(ModelFetch::Loading | ModelFetch::Failed(_)) | None => None,
    };
    let default_model = probed
        .and_then(|probed| probed.models.iter().find(|model| model.is_default))
        .map(|model| model.id.as_str());
    // Levels of chats on other models do not count for the default one.
    let model = model.or(default_model);
    let probe_source = probed.map(|probed| (default_model, probed.thought_options.as_slice()));
    let chats = chats.filter(|chat| chat.provider == provider).map(|chat| {
        (
            chat.selected_model.as_deref(),
            chat.config_options.as_slice(),
        )
    });
    let mut options: Vec<ConfigOption> =
        model_thought_options(probe_source.into_iter().chain(chats), model)
            .into_iter()
            .cloned()
            .collect();
    let chosen = probed.and_then(|probed| {
        let mut models = probed.models.iter();
        models.find(|info| Some(info.id.as_str()) == model)
    });
    if let Some(chosen) = chosen {
        keep_model_efforts(&mut options, &chosen.efforts);
    }
    options
}

#[cfg(test)]
mod tests {
    use creso_agents::{ConfigOption, ConfigOptionChoice, ModelInfo};

    use super::model_choices;

    fn model(id: &str, name: &str) -> ModelInfo {
        ModelInfo {
            id: id.to_owned(),
            display_name: name.to_owned(),
            description: None,
            is_default: false,
            efforts: Vec::new(),
            default_effort: None,
        }
    }

    #[test]
    fn models_prefer_the_model_option_and_dedupe() {
        let option = ConfigOption {
            id: String::from("model"),
            category: Some(String::from("model")),
            label: String::from("Model"),
            current_value: String::from("gpt-5"),
            choices: vec![
                ConfigOptionChoice {
                    value: String::from("gpt-5"),
                    label: String::from("GPT-5"),
                },
                ConfigOptionChoice {
                    value: String::from("gpt-5-mini"),
                    label: String::new(),
                },
            ],
        };
        let with_option = [option];
        let plain = [model("gpt-5", "duplicate"), model("o3", "o3 (slow)")];
        let ignored = [model("ignored", "Ignored")];
        let choices = model_choices([(&with_option[..], &ignored[..]), (&[][..], &plain[..])]);
        let ids: Vec<_> = choices.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["gpt-5", "gpt-5-mini", "o3"]);
        assert_eq!(choices.first().map(|c| c.label.as_str()), Some("GPT-5"));
        assert_eq!(choices.get(1).map(|c| c.label.as_str()), Some("gpt-5-mini"));
    }
}
