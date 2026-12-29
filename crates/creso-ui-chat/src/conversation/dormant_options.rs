//! Fallback composer and option-picker controls for chats whose CLI has not reported
//! `config_options` yet (restored dormant chats, switched providers, or sessions still connecting).

use std::collections::BTreeMap;

use creso_agents::{
    AgentProfilesConfig, AgentRunState, ConfigOption, ConfigOptionChoice, ProviderId,
};
use creso_kit::App;
use creso_ui_agents::editor::AppChats as _;

use crate::AgentSessionState;
use creso_ui_pilot::pilot::{ModelCatalog, ModelChoice};

/// Label shown on a composer config-option button: the matching choice label, otherwise the
/// current value, otherwise the option's own label (never blank).
#[must_use]
pub(crate) fn option_button_label(opt: &ConfigOption) -> &str {
    let current = opt.current_value.trim();
    if let Some(choice) = opt.choices.iter().find(|c| c.value == opt.current_value) {
        let label = choice.label.trim();
        if !label.is_empty() {
            return label;
        }
    }
    if current.is_empty() {
        opt.label.as_str()
    } else {
        current
    }
}

/// Effective model id of a session before its CLI reports `config_options`: the session's own
/// saved model, falling back to the workspace preference for its provider.
#[must_use]
pub(crate) fn effective_dormant_model<'a>(
    selected_model: Option<&'a str>,
    preferred_model: Option<&'a str>,
) -> Option<&'a str> {
    non_empty_trimmed(selected_model).or_else(|| non_empty_trimmed(preferred_model))
}

/// Builds fallback composer controls for `session` using already-known models/thinking options
/// from [`ModelCatalog`] (only read when `session.config_options` lacks a model option).
#[must_use]
pub(super) fn composer_fallback_options(
    session: &AgentSessionState,
    profiles: &AgentProfilesConfig,
    cx: &App,
) -> Option<Vec<ConfigOption>> {
    if session
        .config_options
        .iter()
        .any(ConfigOption::is_model_option)
    {
        return None;
    }
    let provider = session.provider;
    // The catalog and the workspace's defaults name cloud models; a custom server's models are
    // known once the chat is connected.
    if let Some(server) = profiles.profile_custom_server(session.profile_id.as_deref()) {
        return fallback_composer_options(
            &session.config_options,
            session.selected_model.as_deref(),
            server.model.as_deref(),
            &BTreeMap::new(),
            &[],
            &[],
        );
    }
    let preferred_model = profiles.preferred_model_for_workspace(&session.cwd, provider);
    let preferred_config = profiles.preferred_config_for_workspace(&session.cwd, provider);
    let effective_model =
        effective_dormant_model(session.selected_model.as_deref(), preferred_model);
    let known_models = ModelCatalog::menu(provider, &cx.chats_ref());
    let known_thought = ModelCatalog::thought_options(provider, effective_model, &cx.chats_ref());
    fallback_composer_options(
        &session.config_options,
        session.selected_model.as_deref(),
        preferred_model,
        &preferred_config,
        &known_models.choices,
        &known_thought,
    )
}

/// Builds fallback composer controls when `session_options` has no model option yet.
///
/// Returns `None` once the session has its own model option so connected and parked chats incur
/// zero extra allocations.
#[must_use]
pub(crate) fn fallback_composer_options(
    session_options: &[ConfigOption],
    selected_model: Option<&str>,
    preferred_model: Option<&str>,
    preferred_config: &BTreeMap<String, String>,
    known_models: &[ModelChoice],
    known_thought_options: &[ConfigOption],
) -> Option<Vec<ConfigOption>> {
    if session_options.iter().any(ConfigOption::is_model_option) {
        return None;
    }

    let current_model = effective_dormant_model(selected_model, preferred_model)
        .unwrap_or_default()
        .to_owned();
    let mut out = Vec::with_capacity(
        1_usize
            .saturating_add(session_options.len())
            .saturating_add(known_thought_options.len()),
    );
    out.push(ConfigOption {
        id: String::from("model"),
        category: Some(String::from("model")),
        label: String::from(tr!("agents.dormant_options.model")),
        current_value: current_model,
        choices: known_models
            .iter()
            .map(|choice| ConfigOptionChoice {
                value: choice.id.clone(),
                label: choice.label.clone(),
            })
            .collect(),
    });

    for opt in session_options {
        if opt.is_thought_option()
            && opt.current_value.trim().is_empty()
            && let Some(known) = known_thought_options
                .iter()
                .find(|known| known.id == opt.id && !known.choices.is_empty())
        {
            out.push(hydrate_thought_option(known, preferred_config));
        } else {
            out.push(opt.clone());
        }
    }

    for known in known_thought_options {
        if known.choices.is_empty() || out.iter().any(|existing| existing.id == known.id) {
            continue;
        }
        out.push(hydrate_thought_option(known, preferred_config));
    }

    Some(out)
}

/// Resolved state rendered inside the searchable option picker overlay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PickerChoices {
    pub(crate) current_value: String,
    pub(crate) choices: Vec<ConfigOptionChoice>,
    pub(crate) empty_message: Option<String>,
}

/// Inputs used to resolve what the searchable option picker shows for a chat.
pub(crate) struct PickerResolutionInput<'a> {
    pub(crate) option_id: &'a str,
    pub(crate) provider: ProviderId,
    pub(crate) run_state: AgentRunState,
    pub(crate) session_options: &'a [ConfigOption],
    pub(crate) selected_model: Option<&'a str>,
    pub(crate) preferred_model: Option<&'a str>,
    pub(crate) catalog_models: &'a [ModelChoice],
    pub(crate) catalog_loading: bool,
    pub(crate) catalog_error: Option<&'a str>,
}

/// Resolves the active option's choices for the searchable picker: prefers choices reported by the
/// live/parked session and falls back to [`creso_ui_pilot::pilot::ModelCatalog`] for dormant or connecting
/// model pickers.
#[must_use]
pub(crate) fn resolve_picker_choices(input: &PickerResolutionInput<'_>) -> PickerChoices {
    let session_opt = input.session_options.iter().find(|opt| {
        opt.id == input.option_id || (input.option_id == "model" && opt.is_model_option())
    });
    if let Some(opt) = session_opt
        && !opt.choices.is_empty()
    {
        return PickerChoices {
            current_value: opt.current_value.clone(),
            choices: opt.choices.clone(),
            empty_message: None,
        };
    }

    let is_model =
        input.option_id == "model" || session_opt.is_some_and(ConfigOption::is_model_option);
    if is_model {
        let current_value = session_opt
            .and_then(|opt| non_empty_trimmed(Some(opt.current_value.as_str())))
            .or_else(|| effective_dormant_model(input.selected_model, input.preferred_model))
            .unwrap_or_default()
            .to_owned();
        let choices: Vec<ConfigOptionChoice> = input
            .catalog_models
            .iter()
            .map(|choice| ConfigOptionChoice {
                value: choice.id.clone(),
                label: choice.label.clone(),
            })
            .collect();
        let empty_message = choices.is_empty().then(|| {
            if input.catalog_loading || input.run_state == AgentRunState::Connecting {
                String::from(tr!("agents.dormant_options.loading_models"))
            } else if let Some(err) = input.catalog_error {
                tr!("agents.dormant_options.could_not_load_models", err)
            } else {
                tr!(
                    "agents.dormant_options.reported_no_models",
                    provider = input.provider.display_name()
                )
            }
        });
        return PickerChoices {
            current_value,
            choices,
            empty_message,
        };
    }

    let empty_message = (input.run_state == AgentRunState::Connecting)
        .then(|| String::from(tr!("agents.dormant_options.loading_options")));
    PickerChoices {
        current_value: session_opt.map_or_default(|opt| opt.current_value.clone()),
        choices: Vec::new(),
        empty_message,
    }
}

fn hydrate_thought_option(
    known: &ConfigOption,
    preferred_config: &BTreeMap<String, String>,
) -> ConfigOption {
    let preferred = non_empty_trimmed(preferred_config.get(&known.id).map(String::as_str))
        .filter(|value| known.choices.iter().any(|choice| choice.value == *value));
    let current = preferred.or_else(|| {
        non_empty_trimmed(Some(known.current_value.as_str()))
            .filter(|value| known.choices.iter().any(|choice| choice.value == *value))
    });
    let mut option = known.clone();
    current
        .unwrap_or_default()
        .clone_into(&mut option.current_value);
    option
}

fn non_empty_trimmed(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|value| !value.is_empty())
}

#[cfg(test)]
mod tests;
