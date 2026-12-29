use std::collections::BTreeMap;

use creso_core::thinking::ThinkingLevel;

use super::{
    ThinkingChoice, config_with_thinking, keep_model_efforts, menu_choices, model_thought_options,
    resolve_thinking, thinking_choices,
};
use crate::{ConfigOption, ConfigOptionChoice};

fn option(id: &str, category: Option<&str>, values: &[&str]) -> ConfigOption {
    ConfigOption {
        id: id.to_owned(),
        category: category.map(ToOwned::to_owned),
        label: id.to_owned(),
        current_value: values.first().map_or_else(String::new, |v| (*v).to_owned()),
        choices: values
            .iter()
            .map(|v| ConfigOptionChoice {
                value: (*v).to_owned(),
                label: v.to_uppercase(),
            })
            .collect(),
    }
}

fn level(option: &str, value: &str) -> ThinkingLevel {
    ThinkingLevel {
        option: option.to_owned(),
        value: value.to_owned(),
    }
}

#[test]
fn choices_keep_only_thought_options_and_dedupe() {
    let probe = [
        option("model", Some("model"), &["sonnet", "opus"]),
        option("effort", Some("thought_level"), &["low", "high"]),
        option("mode", Some("mode"), &["plan"]),
    ];
    let chat = [option("effort", None, &["high", "max"])];
    let options = model_thought_options([(None, &probe[..]), (Some("opus"), &chat[..])], None);
    let choices = thinking_choices(options);
    let values: Vec<_> = choices.iter().map(|c| c.thinking.value.as_str()).collect();
    assert_eq!(values, ["low", "high", "max"]);
    assert_eq!(choices.first().map(|c| c.label.as_str()), Some("LOW"));
}

#[test]
fn choices_prefer_sources_that_ran_the_model() {
    let probe = [option("effort", None, &["low", "high"])];
    let opus = [option("effort", None, &["low", "high", "max"])];
    let sources = [(Some("sonnet"), &probe[..]), (Some("opus"), &opus[..])];
    let count = |model| thinking_choices(model_thought_options(sources, model)).len();
    assert_eq!(count(Some("opus")), 3);
    // No chat ran this model: everything counts.
    assert_eq!(count(Some("haiku")), 3);
    assert_eq!(count(Some("sonnet")), 2);
    assert_eq!(model_thought_options(sources, Some("sonnet")).len(), 1);
}

#[test]
fn issue_override_wins_over_the_entry() {
    let known = [option("effort", None, &["low", "high"])];
    let issue = level("effort", "low");
    let entry = level("effort", "high");
    assert_eq!(
        resolve_thinking(Some(&issue), Some(&entry), &known),
        Some(issue.clone())
    );
    assert_eq!(
        resolve_thinking(None, Some(&entry), &known),
        Some(entry.clone())
    );
    assert_eq!(resolve_thinking(None, None, &known), None);
}

#[test]
fn levels_the_provider_does_not_offer_fall_through() {
    let codex = [option(
        "reasoning_effort",
        Some("thought_level"),
        &["low", "high"],
    )];
    // Chosen for another provider: mapped onto this provider's option with the same value.
    assert_eq!(
        resolve_thinking(Some(&level("effort", "high")), None, &codex),
        Some(level("reasoning_effort", "high"))
    );
    // Not offered here: the entry's level is used instead, then the workspace's config.
    assert_eq!(
        resolve_thinking(
            Some(&level("effort", "max")),
            Some(&level("reasoning_effort", "low")),
            &codex
        ),
        Some(level("reasoning_effort", "low"))
    );
    assert_eq!(
        resolve_thinking(Some(&level("effort", "max")), None, &codex),
        None
    );
    // Nothing known about the provider yet: the stored level is sent as is.
    assert_eq!(
        resolve_thinking(Some(&level("effort", "max")), None, &[]),
        Some(level("effort", "max"))
    );
}

#[test]
fn config_replaces_preferred_thinking_and_keeps_the_rest() {
    let preferred: BTreeMap<String, String> = [
        ("thought_level", "low"),
        ("llm_thinking", "off"),
        ("mode", "plan"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
    .collect();
    let known = [option("llm_thinking", Some("thinking"), &["off", "on"])];
    let unchanged = config_with_thinking(preferred.clone(), None, &known);
    assert_eq!(unchanged, preferred);
    let config = config_with_thinking(preferred, Some(&level("effort", "high")), &known);
    let pairs: Vec<_> = config
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    assert_eq!(pairs, [("effort", "high"), ("mode", "plan")]);
}

#[test]
fn thinking_round_trips_through_json() -> Result<(), serde_json::Error> {
    let thinking = level("reasoning_effort", "high");
    let json = serde_json::to_string(&thinking)?;
    assert_eq!(json, r#"{"option":"reasoning_effort","value":"high"}"#);
    assert_eq!(serde_json::from_str::<ThinkingLevel>(&json)?, thinking);
    Ok(())
}

#[test]
fn saved_levels_stay_selectable() {
    let known = vec![ThinkingChoice {
        thinking: level("effort", "low"),
        label: String::from("Low"),
    }];
    let choices = menu_choices(known.clone(), Some(&level("effort", "max")));
    let labels: Vec<_> = choices
        .iter()
        .map(|c| c.as_ref().map(|c| c.label.as_str()))
        .collect();
    assert_eq!(labels, [None, Some("Low"), Some("Max")]);
    assert_eq!(menu_choices(known, Some(&level("effort", "low"))).len(), 2);
}

#[test]
fn a_models_own_efforts_limit_the_levels() {
    let all = [option("effort", None, &["low", "medium", "high"])];
    let efforts = |values: &[&str]| option("", None, values).choices;
    for (listed, left) in [
        (&["medium", "high", "xhigh"][..], &["medium", "high"][..]),
        (&["none"], &["low", "medium", "high"]),
        (&[], &["low", "medium", "high"]),
    ] {
        let mut options = all.clone();
        keep_model_efforts(&mut options, &efforts(listed));
        let choices = thinking_choices(&options);
        let values: Vec<_> = choices.iter().map(|c| c.thinking.value.as_str()).collect();
        assert_eq!(values, left, "{listed:?}");
    }
}
