use std::collections::BTreeMap;

use creso_agents::{AgentRunState, ConfigOption, ConfigOptionChoice, ProviderId};

use super::{
    PickerResolutionInput, fallback_composer_options, option_button_label, resolve_picker_choices,
};
use creso_ui_pilot::pilot::ModelChoice;

fn model_option(current: &str, choices: &[(&str, &str)]) -> ConfigOption {
    ConfigOption {
        id: String::from("model"),
        category: Some(String::from("model")),
        label: String::from("Model"),
        current_value: current.to_owned(),
        choices: choices
            .iter()
            .map(|(value, label)| ConfigOptionChoice {
                value: (*value).to_owned(),
                label: (*label).to_owned(),
            })
            .collect(),
    }
}

fn effort_option(current: &str, choices: &[(&str, &str)]) -> ConfigOption {
    ConfigOption {
        id: String::from("reasoning_effort"),
        category: Some(String::from("thought_level")),
        label: String::from("Effort"),
        current_value: current.to_owned(),
        choices: choices
            .iter()
            .map(|(value, label)| ConfigOptionChoice {
                value: (*value).to_owned(),
                label: (*label).to_owned(),
            })
            .collect(),
    }
}

fn catalog_choice(id: &str, label: &str) -> ModelChoice {
    ModelChoice {
        id: id.to_owned(),
        label: label.to_owned(),
    }
}

#[test]
fn option_button_label_never_renders_blank() {
    let empty_model = model_option("", &[]);
    assert_eq!(option_button_label(&empty_model), "Model");

    let raw_id = model_option("gpt-5.4", &[]);
    assert_eq!(option_button_label(&raw_id), "gpt-5.4");

    let named = model_option("gpt-5.4", &[("gpt-5.4", "GPT-5.4")]);
    assert_eq!(option_button_label(&named), "GPT-5.4");

    let cleared_effort = effort_option("   ", &[("low", "Low")]);
    assert_eq!(option_button_label(&cleared_effort), "Effort");
}

#[test]
fn fallback_composer_options_returns_none_when_session_already_has_model() {
    let existing = [model_option("gpt-5.4", &[("gpt-5.4", "GPT-5.4")])];
    assert!(
        fallback_composer_options(
            &existing,
            Some("gpt-5.4"),
            None,
            &BTreeMap::new(),
            &[catalog_choice("o3", "o3")],
            &[effort_option("medium", &[("medium", "Medium")])],
        )
        .is_none()
    );
}

#[test]
fn fallback_composer_options_synthesizes_model_and_known_thinking_for_dormant_chat()
-> Result<(), &'static str> {
    let preferred_config =
        BTreeMap::from([(String::from("reasoning_effort"), String::from("high"))]);
    let options = fallback_composer_options(
        &[],
        Some("gpt-5.4"),
        Some("o3"),
        &preferred_config,
        &[
            catalog_choice("gpt-5.4", "GPT-5.4"),
            catalog_choice("o3", "o3"),
        ],
        &[effort_option(
            "medium",
            &[("low", "Low"), ("medium", "Medium"), ("high", "High")],
        )],
    )
    .ok_or("expected fallback options")?;

    assert_eq!(options.len(), 2);
    let model = options.first().ok_or("missing model option")?;
    assert!(model.is_model_option());
    assert_eq!(model.current_value, "gpt-5.4");
    assert_eq!(option_button_label(model), "GPT-5.4");

    let effort = options.get(1).ok_or("missing effort option")?;
    assert!(effort.is_thought_option());
    assert_eq!(effort.current_value, "high");
    assert_eq!(option_button_label(effort), "High");
    Ok(())
}

#[test]
fn fallback_composer_options_uses_workspace_preference_and_replaces_cleared_thought()
-> Result<(), &'static str> {
    let cleared = [effort_option("", &[("max", "Max")])];
    let replacement = [effort_option(
        "medium",
        &[("low", "Low"), ("medium", "Medium")],
    )];
    let options = fallback_composer_options(
        &cleared,
        None,
        Some("claude-sonnet-4-6"),
        &BTreeMap::new(),
        &[],
        &replacement,
    )
    .ok_or("expected fallback options")?;

    assert_eq!(options.len(), 2);
    let model = options.first().ok_or("missing model option")?;
    assert_eq!(model.current_value, "claude-sonnet-4-6");
    assert_eq!(option_button_label(model), "claude-sonnet-4-6");

    let effort = options.get(1).ok_or("missing effort option")?;
    assert_eq!(effort.current_value, "medium");
    assert_eq!(effort.choices.len(), 2);
    Ok(())
}

#[test]
fn resolve_picker_choices_prefers_session_options_then_catalog_with_status_messages() {
    let live_options = [model_option("live-1", &[("live-1", "Live 1")])];
    let from_session = resolve_picker_choices(&PickerResolutionInput {
        option_id: "model",
        provider: ProviderId::Codex,
        run_state: AgentRunState::Idle,
        session_options: &live_options,
        selected_model: Some("stale"),
        preferred_model: None,
        catalog_models: &[catalog_choice("cat-1", "Catalog 1")],
        catalog_loading: false,
        catalog_error: None,
    });
    assert_eq!(from_session.current_value, "live-1");
    assert_eq!(from_session.choices.len(), 1);
    assert_eq!(from_session.empty_message, None);

    let from_catalog = resolve_picker_choices(&PickerResolutionInput {
        option_id: "model",
        provider: ProviderId::Codex,
        run_state: AgentRunState::Idle,
        session_options: &[],
        selected_model: Some("gpt-5.4"),
        preferred_model: None,
        catalog_models: &[catalog_choice("gpt-5.4", "GPT-5.4")],
        catalog_loading: false,
        catalog_error: None,
    });
    assert_eq!(from_catalog.current_value, "gpt-5.4");
    assert_eq!(from_catalog.choices.len(), 1);
    assert_eq!(from_catalog.empty_message, None);

    let loading = resolve_picker_choices(&PickerResolutionInput {
        option_id: "model",
        provider: ProviderId::Claude,
        run_state: AgentRunState::Idle,
        session_options: &[],
        selected_model: None,
        preferred_model: None,
        catalog_models: &[],
        catalog_loading: true,
        catalog_error: None,
    });
    assert_eq!(loading.choices, []);
    assert_eq!(loading.empty_message.as_deref(), Some("Loading models…"));

    let failed = resolve_picker_choices(&PickerResolutionInput {
        option_id: "model",
        provider: ProviderId::Claude,
        run_state: AgentRunState::Idle,
        session_options: &[],
        selected_model: None,
        preferred_model: None,
        catalog_models: &[],
        catalog_loading: false,
        catalog_error: Some("not signed in"),
    });
    assert_eq!(
        failed.empty_message.as_deref(),
        Some("Could not load models: not signed in")
    );
}
