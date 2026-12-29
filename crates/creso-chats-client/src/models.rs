//! Models of the providers, for the pickers.

use creso_agents::{ConfigOption, ModelInfo, ProbedModels};
use serde::{Deserialize, Serialize};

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
