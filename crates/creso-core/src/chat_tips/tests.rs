use std::error::Error;

use super::{TIPS, TipContext, main_language};
use crate::agent_delegation::DelegationTarget;
use crate::{AppConfig, LanguageId};

/// Every tip a config still gives, one per day.
fn all_tips(config: &mut AppConfig, context: &TipContext) -> Vec<String> {
    (0..20)
        .filter_map(|day| config.take_chat_tip(&format!("day-{day}"), context))
        .collect()
}

fn full_context() -> TipContext {
    TipContext {
        missing_language: Some("Python"),
        reviewer: Some("Codex"),
    }
}

#[test]
fn one_tip_a_day_and_every_tip_once() {
    let mut config = AppConfig {
        agent_setup_changes: true,
        ..AppConfig::default()
    };
    config.agent_delegation.enabled = true;
    config
        .agent_delegation
        .add_target(DelegationTarget::new("codex", None));

    assert!(config.chat_tip_due("monday"));
    let first = config.take_chat_tip("monday", &full_context());
    assert!(first.is_some_and(|tip| tip.contains("theme")));
    assert!(!config.chat_tip_due("monday"));
    assert_eq!(config.take_chat_tip("monday", &full_context()), None);

    let rest = all_tips(&mut config, &full_context());
    assert_eq!(rest.len(), TIPS.len() - 1);
    assert!(rest.contains(&String::from("Set up CresoEdit for Python")));
    assert!(rest.contains(&String::from("Ask Codex to review my uncommitted changes")));
    assert!(!config.chat_tip_due("later"));
}

#[test]
fn tips_for_features_that_are_off_wait_until_they_are_on() {
    let mut config = AppConfig::default();
    let shown = all_tips(&mut config, &full_context());
    assert_eq!(shown.len(), 3, "{shown:?}");
    assert!(!shown.iter().any(|tip| tip.contains("routine")));

    config.agent_setup_changes = true;
    let next = config.take_chat_tip("later", &TipContext::default());
    // No missing language here, so the language tip is skipped but not used up.
    assert!(next.is_some_and(|tip| tip.contains("routine")));
    let next = config.take_chat_tip("even later", &full_context());
    assert_eq!(next.as_deref(), Some("Set up CresoEdit for Python"));
}

#[test]
fn a_day_without_a_fitting_tip_uses_nothing_up() {
    let mut config = AppConfig {
        cresoedit_mcp_server: false,
        agent_setup_changes: true,
        ..AppConfig::default()
    };
    assert_eq!(config.take_chat_tip("monday", &full_context()), None);
    assert!(config.chat_tips.is_default());
}

#[test]
fn turned_off_tips_never_show() {
    let mut config = AppConfig {
        agent_chat_tips: false,
        ..AppConfig::default()
    };
    assert!(!config.chat_tip_due("monday"));
    assert_eq!(config.take_chat_tip("monday", &full_context()), None);
}

#[test]
fn setting_and_progress_survive_a_reload() -> Result<(), Box<dyn Error>> {
    let missing: AppConfig = toml::from_str("")?;
    assert!(missing.agent_chat_tips);
    let mut config = AppConfig::default();
    assert!(!config.render_toml()?.contains("[chat_tips]"));
    config.take_chat_tip("2026-12-23", &TipContext::default());
    config.agent_chat_tips = false;
    let loaded: AppConfig = toml::from_str(&config.render_toml()?)?;
    assert!(!loaded.agent_chat_tips);
    assert_eq!(loaded.chat_tips, config.chat_tips);
    assert!(!config.render_shareable_toml()?.contains("2026-12-23"));
    Ok(())
}

#[test]
fn main_language_ignores_data_files_and_breaks_ties_by_order() {
    use LanguageId::{Go, Json, Markdown, Python, Rust};
    assert_eq!(
        main_language([Json, Json, Json, Markdown, Python]),
        Some(Python)
    );
    assert_eq!(main_language([Go, Rust, Python, Python]), Some(Python));
    assert_eq!(main_language([Go, Rust]), Some(Rust));
    assert_eq!(main_language([Json, Markdown]), None);
}
