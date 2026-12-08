//! Helpers for lightweight oneshot agent turns (commit messages, titles).

use crate::{ModelInfo, ProviderId};

/// Known fast Codex model used by chat-title generation.
pub const CODEX_FAST_MODEL: &str = "gpt-5.6-luna";

/// Fast-model name tokens, most preferred first.
const FAST_MODEL_HINTS: &[&str] = &[
    "luna", "haiku", "flash", "mini", "nano", "lite", "small", "fast",
];

/// Picks the lightest available model for a text-only oneshot turn.
///
/// Prefers provider-specific known-fast IDs, then the listed model whose name carries the
/// most preferred fast-model hint (lowest reasoning effort first, then list order). Returns
/// `None` when the list is empty.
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
        .enumerate()
        .filter_map(|(idx, model)| {
            let hint = fast_hint_rank(&model.id)
                .into_iter()
                .chain(fast_hint_rank(&model.display_name))
                .min()?;
            Some(((hint, effort_rank(&model.id), idx), model))
        })
        .min_by_key(|(rank, _)| *rank)
        .map(|(_, model)| model)
        .or_else(|| models.iter().find(|model| model.is_default))
        .or_else(|| models.first())
        .map(|model| model.id.clone())
}

/// Model for a oneshot turn: the `wanted` model when the provider lists it (or lists nothing),
/// otherwise the lightest available one ([`pick_fast_oneshot_model`]).
///
/// `wanted` is a model the user picked for the task (e.g. the Inline edit model); `None` or a
/// blank value means "a small fast model".
pub fn oneshot_model_choice(
    provider: ProviderId,
    wanted: Option<&str>,
    models: &[ModelInfo],
) -> Option<String> {
    wanted
        .map(str::trim)
        .filter(|wanted| !wanted.is_empty())
        .filter(|wanted| models.is_empty() || models.iter().any(|m| m.id == *wanted))
        .map(ToOwned::to_owned)
        .or_else(|| pick_fast_oneshot_model(provider, models))
}

/// Returns `true` when `label` looks like a lightweight / fast model name.
pub fn is_fast_model_label(label: &str) -> bool {
    fast_hint_rank(label).is_some()
}

/// Position of the most preferred fast hint among the name tokens of `label`.
///
/// Only the base name counts: Cursor appends parameters such as `[effort=high,fast=false]`,
/// and whole tokens are compared so that `gemini` does not match `mini`.
fn fast_hint_rank(label: &str) -> Option<usize> {
    let base = label.split('[').next().unwrap_or(label);
    FAST_MODEL_HINTS.iter().position(|hint| {
        base.split(|c: char| !c.is_ascii_alphanumeric())
            .any(|token| token.eq_ignore_ascii_case(hint))
    })
}

/// Reasoning effort encoded in a Cursor-style model id (`name[reasoning=low,…]`); lower is faster.
fn effort_rank(model_id: &str) -> u8 {
    let params = model_id
        .split_once('[')
        .map_or("", |(_, rest)| rest.trim_end_matches(']'));
    params
        .split(',')
        .filter_map(|pair| pair.split_once('='))
        .find(|(key, _)| matches!(key.trim(), "reasoning" | "reasoning_effort" | "effort"))
        .map_or(2, |(_, value)| match value.trim() {
            "none" | "minimal" => 0,
            "low" => 1,
            "medium" => 2,
            "high" => 3,
            _ => 4,
        })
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
mod tests;
