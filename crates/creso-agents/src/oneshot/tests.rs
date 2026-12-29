use super::*;

fn model(id: &str, display: &str, is_default: bool) -> ModelInfo {
    ModelInfo {
        id: String::from(id),
        display_name: String::from(display),
        description: None,
        is_default,
        efforts: Vec::new(),
        default_effort: None,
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

fn is_fast_hint(label: &str) -> bool {
    fast_hint_rank(label).is_some()
}

#[test]
fn cursor_params_and_substrings_do_not_count_as_fast_hints() {
    assert!(!is_fast_hint(
        "grok-4.7[context=256k,reasoning_effort=high,fast=true]"
    ));
    assert!(!is_fast_hint(
        "gpt-6.2-sol[context=272k,reasoning=high,fast=false]"
    ));
    assert!(!is_fast_hint("gemini-4-neon"));
    assert!(is_fast_hint("gpt-5.4-mini[reasoning=medium]"));
    assert!(is_fast_hint("grok-code-fast-1"));
}

#[test]
fn cursor_picks_preferred_hint_with_lowest_effort() {
    let models = vec![
        model("default[]", "default", true),
        model(
            "grok-4.7[context=256k,reasoning_effort=high,fast=true]",
            "grok-4.7",
            false,
        ),
        model(
            "gemini-4-neon[context=300k,reasoning_effort=high]",
            "gemini-4-neon",
            false,
        ),
        model(
            "gemini-3.8-flash[reasoning_effort=high]",
            "gemini-3.8-flash",
            false,
        ),
        model(
            "claude-haiku-5-5[thinking=true,reasoning_effort=high]",
            "claude-haiku-5-5",
            false,
        ),
        model(
            "claude-haiku-4-5[thinking=true,effort=low]",
            "claude-haiku-4-5",
            false,
        ),
        model("gpt-5.4-mini[reasoning=medium]", "gpt-5.4-mini", false),
    ];
    assert_eq!(
        pick_fast_oneshot_model(ProviderId::Cursor, &models).as_deref(),
        Some("claude-haiku-4-5[thinking=true,effort=low]")
    );
}

#[test]
fn falls_back_to_default_without_fast_hints() {
    let models = vec![
        model(
            "gemini-4-neon[reasoning_effort=high]",
            "gemini-4-neon",
            false,
        ),
        model("default[]", "default", true),
    ];
    assert_eq!(
        pick_fast_oneshot_model(ProviderId::Cursor, &models).as_deref(),
        Some("default[]")
    );
}

#[test]
fn oneshot_model_choice_prefers_a_listed_wanted_model() {
    let models = vec![
        model("claude-opus", "Claude Opus", true),
        model("claude-haiku-4-5", "Claude Haiku", false),
    ];
    assert_eq!(
        oneshot_model_choice(ProviderId::Claude, Some(" claude-opus "), &models).as_deref(),
        Some("claude-opus")
    );
    assert_eq!(
        oneshot_model_choice(ProviderId::Claude, None, &models).as_deref(),
        Some("claude-haiku-4-5")
    );
    assert_eq!(
        oneshot_model_choice(ProviderId::Claude, Some("  "), &models).as_deref(),
        Some("claude-haiku-4-5")
    );
}

#[test]
fn oneshot_model_choice_falls_back_when_the_wanted_model_is_gone() {
    let models = vec![model("gpt-5.4", "GPT-5.4", true)];
    assert_eq!(
        oneshot_model_choice(ProviderId::Codex, Some("removed-model"), &models).as_deref(),
        Some("gpt-5.4")
    );
    assert_eq!(
        oneshot_model_choice(ProviderId::Cursor, Some("auto"), &[]).as_deref(),
        Some("auto")
    );
}
