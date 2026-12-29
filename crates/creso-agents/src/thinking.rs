//! Thinking level (reasoning effort) of runs CresoEdit starts: Creso Pilot, routines, and
//! delegated subagents.
//!
//! The choices a provider offers, which level a run uses (for the Pilot: issue override →
//! provider entry → the workspace's preferred config), and how it is merged into the CLI's start
//! config.

use std::collections::BTreeMap;

use creso_core::thinking::ThinkingLevel;

use crate::{ConfigOption, ConfigOptionChoice};

/// Option ids the CLIs use for their thinking level; replaced when a chosen level is applied, so
/// the workspace's preferred level cannot win over it.
const THOUGHT_OPTION_IDS: [&str; 4] = ["reasoning_effort", "thought_level", "thinking", "effort"];

/// One selectable thinking level.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThinkingChoice {
    /// The level that is stored when chosen.
    pub thinking: ThinkingLevel,
    /// Display label.
    pub label: String,
}

fn thought_options(options: &[ConfigOption]) -> impl Iterator<Item = &ConfigOption> {
    options
        .iter()
        .filter(|opt| !opt.is_model_option() && opt.is_thought_option())
}

/// Thought options for `model` (`None` = the provider's default model).
///
/// Taken from what the provider's CLI reported: `sources` pairs the model a source ran (when known) with its config options.
/// Sources that ran `model` win when they offer levels; otherwise all sources count.
pub fn model_thought_options<'a>(
    sources: impl IntoIterator<Item = (Option<&'a str>, &'a [ConfigOption])>,
    model: Option<&str>,
) -> Vec<&'a ConfigOption> {
    let sources: Vec<_> = sources.into_iter().collect();
    let model = model.map(str::trim).filter(|m| !m.is_empty());
    let same_model = |source: Option<&str>| model.is_some() && source == model;
    let pick_same = sources.iter().any(|(source, options)| {
        same_model(*source) && thought_options(options).any(|opt| !opt.choices.is_empty())
    });
    sources
        .into_iter()
        .filter(|(source, _)| !pick_same || same_model(*source))
        .flat_map(|(_, options)| thought_options(options))
        .collect()
}

/// Selectable levels of `options` (see [`model_thought_options`]); order is kept and duplicates
/// are dropped.
pub fn thinking_choices<'a>(
    options: impl IntoIterator<Item = &'a ConfigOption>,
) -> Vec<ThinkingChoice> {
    let mut out: Vec<ThinkingChoice> = Vec::new();
    for option in options {
        for choice in &option.choices {
            let value = choice.value.trim();
            let known = out
                .iter()
                .any(|c| c.thinking.option == option.id && c.thinking.value == value);
            if value.is_empty() || known {
                continue;
            }
            let label = choice.label.trim();
            out.push(ThinkingChoice {
                thinking: ThinkingLevel {
                    option: option.id.clone(),
                    value: value.to_owned(),
                },
                label: if label.is_empty() { value } else { label }.to_owned(),
            });
        }
    }
    out
}

/// Menu entries: "Default" (`None`), the `known` levels, and a `current` level the CLI did not
/// report.
pub fn menu_choices(
    known: Vec<ThinkingChoice>,
    current: Option<&ThinkingLevel>,
) -> Vec<Option<ThinkingChoice>> {
    let missing = current
        .filter(|current| !known.iter().any(|choice| &choice.thinking == *current))
        .map(|current| ThinkingChoice {
            thinking: current.clone(),
            label: current.label(),
        });
    std::iter::once(None)
        .chain(known.into_iter().map(Some))
        .chain(missing.map(Some))
        .collect()
}

/// Limits the levels of `options` to the `efforts` the provider lists for the chosen model. An
/// option that shares no level with them stays as it is.
pub fn keep_model_efforts(options: &mut [ConfigOption], efforts: &[ConfigOptionChoice]) {
    for option in options {
        let listed = |choice: &ConfigOptionChoice| efforts.iter().any(|e| e.value == choice.value);
        if option.choices.iter().any(listed) {
            option.choices.retain(listed);
        }
    }
}

/// `thinking` as a provider whose CLI reported `known` options understands it: unchanged when
/// nothing is known about the provider or it has the same option and value; mapped onto another
/// thought option that offers the same value (a level chosen for another provider); `None` when
/// the provider does not offer that value.
fn fit(thinking: &ThinkingLevel, known: &[ConfigOption]) -> Option<ThinkingLevel> {
    let offers = |opt: &&ConfigOption| {
        opt.choices.is_empty() || opt.choices.iter().any(|c| c.value == thinking.value)
    };
    if thought_options(known).next().is_none() {
        return Some(thinking.clone());
    }
    if thought_options(known).any(|opt| opt.id == thinking.option && offers(&opt)) {
        return Some(thinking.clone());
    }
    thought_options(known)
        .filter(|opt| !opt.choices.is_empty())
        .find(offers)
        .map(|opt| ThinkingLevel {
            option: opt.id.clone(),
            value: thinking.value.clone(),
        })
}

/// The level a run uses: the issue's override, else the provider entry's level.
///
/// Each counts only when the provider (with the `known` options its CLI reported) offers it.
/// `None` keeps the workspace's preferred config.
pub fn resolve_thinking(
    issue: Option<&ThinkingLevel>,
    entry: Option<&ThinkingLevel>,
    known: &[ConfigOption],
) -> Option<ThinkingLevel> {
    issue
        .and_then(|t| fit(t, known))
        .or_else(|| entry.and_then(|t| fit(t, known)))
}

/// Start config for a run: the workspace's preferred `config` with `thinking` (when set) in
/// place of any preferred thinking level.
pub fn config_with_thinking(
    mut config: BTreeMap<String, String>,
    thinking: Option<&ThinkingLevel>,
    known: &[ConfigOption],
) -> BTreeMap<String, String> {
    let Some(thinking) = thinking else {
        return config;
    };
    let option = thinking.option.trim();
    let value = thinking.value.trim();
    if option.is_empty() || value.is_empty() {
        return config;
    }
    config.retain(|id, _| {
        !THOUGHT_OPTION_IDS.contains(&id.as_str()) && !thought_options(known).any(|o| &o.id == id)
    });
    config.insert(option.to_owned(), value.to_owned());
    config
}

#[cfg(test)]
mod tests;
