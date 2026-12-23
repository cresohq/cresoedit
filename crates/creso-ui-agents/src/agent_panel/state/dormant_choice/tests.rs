use std::path::PathBuf;

use creso_agents::{ConfigOption, ConfigOptionChoice, ProviderId};

use super::{AgentSessionState, DormantChoice};

fn dormant() -> AgentSessionState {
    let mut session = AgentSessionState::new(
        1,
        "chat".into(),
        PathBuf::from("workspace"),
        ProviderId::Codex,
        None,
        None,
        "Example".into(),
    );
    session.mark_parked();
    session
}

fn effort(current: &str) -> ConfigOption {
    ConfigOption {
        id: "reasoning_effort".into(),
        category: Some("thought_level".into()),
        label: "Effort".into(),
        current_value: current.into(),
        choices: Vec::new(),
    }
}

#[test]
fn model_choice_becomes_the_start_model() {
    let mut session = dormant();
    let choice = session.choose_while_dormant("model", " gpt-5 ", &[]);
    assert_eq!(choice, Some(DormantChoice::Model));
    assert_eq!(session.selected_model.as_deref(), Some("gpt-5"));
}

#[test]
fn model_choice_updates_a_reported_model_option() {
    let mut session = dormant();
    let mut model = effort("old");
    model.id = "model_id".into();
    model.category = Some("model".into());
    session.config_options.push(model);
    assert_eq!(
        session.choose_while_dormant("model", "o3", &[]),
        Some(DormantChoice::Model)
    );
    let current = session
        .config_options
        .first()
        .map(|o| o.current_value.as_str());
    assert_eq!(current, Some("o3"));
}

#[test]
fn thinking_choice_applies_on_connect() {
    let mut session = dormant();
    let choice = session.choose_while_dormant("reasoning_effort", "high", &[effort("")]);
    assert_eq!(choice, Some(DormantChoice::Thinking));
    let overrides = session.thought_config_overrides();
    assert_eq!(
        overrides.get("reasoning_effort").map(String::as_str),
        Some("high")
    );

    let again = session.choose_while_dormant("reasoning_effort", "low", &[]);
    assert_eq!(again, Some(DormantChoice::Thinking));
    assert_eq!(session.config_options.len(), 1);
    assert_eq!(
        session
            .thought_config_overrides()
            .get("reasoning_effort")
            .map(String::as_str),
        Some("low")
    );
}

#[test]
fn unknown_options_and_connected_chats_are_left_alone() {
    let mut session = dormant();
    assert_eq!(
        session.choose_while_dormant("mode", "plan", &[effort("")]),
        None
    );
    assert_eq!(session.choose_while_dormant("model", "  ", &[]), None);
    session.hub_connected = true;
    assert_eq!(session.choose_while_dormant("model", "gpt-5", &[]), None);
    assert_eq!(session.config_options.len(), 0);
    assert_eq!(session.selected_model, None);
}

#[test]
fn model_change_clears_levels_the_new_model_lacks() {
    let mut session = dormant();
    let mut max = effort("max");
    max.choices = vec![ConfigOptionChoice {
        value: "max".into(),
        label: "Max".into(),
    }];
    session.config_options.push(max);
    session.drop_unoffered_thinking(&[]);
    assert_eq!(session.thought_config_overrides().len(), 1);

    let mut low_only = effort("");
    low_only.choices = vec![ConfigOptionChoice {
        value: "low".into(),
        label: "Low".into(),
    }];
    session.drop_unoffered_thinking(&[low_only]);
    assert_eq!(session.thought_config_overrides().len(), 0);
}

#[test]
fn a_chat_lists_only_the_models_it_knows() {
    let mut session = dormant();
    assert!(session.is_unoffered_model("model", "gpt-5"));
    assert!(!session.is_unoffered_model("reasoning_effort", "high"));
    let mut model = effort("qwen3-4b");
    model.id = "model_id".into();
    model.category = Some("model".into());
    model.choices.push(ConfigOptionChoice {
        value: "qwen3-4b".into(),
        label: String::new(),
    });
    session.config_options.push(model);
    for option in ["model", "model_id"] {
        assert!(!session.is_unoffered_model(option, " qwen3-4b "));
        assert!(session.is_unoffered_model(option, "gpt-5"));
    }
}
