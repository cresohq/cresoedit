use creso_agents::ProviderId;

use super::{EnvVar, FinishMode, PilotProvider, PilotSettings};
use crate::thinking::PilotThinking;

fn level(option: &str, value: &str) -> PilotThinking {
    PilotThinking {
        option: option.to_owned(),
        value: value.to_owned(),
    }
}

#[test]
fn defaults_match_the_issue() {
    let settings = PilotSettings::default();
    assert_eq!(settings.pickup_label(), "agent:ready");
    assert_eq!(settings.finish, FinishMode::OpenPr);
    assert_eq!(settings.providers.len(), 0);
    assert_eq!(settings.retry_secs(), 300);
    assert!(settings.notifications);
    assert!(!settings.full_auto_confirmed);
}

#[test]
fn override_goes_first_without_duplicates() {
    let mut settings = PilotSettings {
        providers: vec![
            PilotProvider::new(ProviderId::Codex),
            PilotProvider::new(ProviderId::Claude),
        ],
        ..PilotSettings::default()
    };
    settings
        .issue_overrides
        .insert(4, PilotProvider::new(ProviderId::Claude));
    let order: Vec<_> = settings
        .providers_for(4)
        .iter()
        .map(|p| p.provider)
        .collect();
    assert_eq!(order, [ProviderId::Claude, ProviderId::Codex]);
    let plain: Vec<_> = settings
        .providers_for(5)
        .iter()
        .map(|p| p.provider)
        .collect();
    assert_eq!(plain, [ProviderId::Codex, ProviderId::Claude]);
}

#[test]
fn env_expands_project_and_skips_empty_keys() {
    let settings = PilotSettings {
        env: vec![
            EnvVar {
                key: String::from(" CARGO_TARGET_DIR "),
                value: String::from("{project}/target"),
            },
            EnvVar {
                key: String::new(),
                value: String::from("x"),
            },
        ],
        ..PilotSettings::default()
    };
    assert_eq!(
        settings.run_env("/p"),
        [(String::from("CARGO_TARGET_DIR"), String::from("/p/target"))]
    );
}

#[test]
fn env_lines_round_trip() {
    let vars = EnvVar::parse_lines(
        "# shared cache\nCARGO_TARGET_DIR = {project}/target\n\nbad line\n=x\nA=b=c",
    );
    assert_eq!(vars.len(), 2);
    assert_eq!(vars.get(1).map(|v| v.value.as_str()), Some("b=c"));
    assert_eq!(
        EnvVar::format_lines(&vars),
        "CARGO_TARGET_DIR={project}/target\nA=b=c"
    );
    assert_eq!(super::provider_block_reason(true, true), None);
    assert!(super::provider_block_reason(false, true).is_some());
    assert!(super::provider_block_reason(true, false).is_some());
}

#[test]
fn old_files_without_new_fields_load_with_defaults() -> Result<(), serde_json::Error> {
    let settings: PilotSettings = serde_json::from_str(
        r#"{"finish":"merge_into_base","providers":[{"provider":"codex","model":"gpt-5"}],"issue_overrides":{"7":{"provider":"claude"}}}"#,
    )?;
    assert_eq!(settings.finish, FinishMode::MergeIntoBase);
    assert_eq!(settings.retry_minutes, 5);
    assert!(settings.issue_thinking.is_empty());
    assert_eq!(settings.providers.first().map(|p| &p.thinking), Some(&None));
    assert_eq!(
        settings.issue_overrides.get(&7).map(|p| &p.thinking),
        Some(&None)
    );
    Ok(())
}

#[test]
fn thinking_round_trips_and_default_is_not_written() -> Result<(), serde_json::Error> {
    let plain = serde_json::to_string(&PilotProvider::new(ProviderId::Codex))?;
    assert!(!plain.contains("thinking"));
    let mut settings = PilotSettings::default();
    let mut entry = PilotProvider::new(ProviderId::Codex);
    entry.thinking = Some(level("reasoning_effort", "high"));
    settings.providers.push(entry);
    settings.issue_thinking.insert(3, level("effort", "low"));
    let json = serde_json::to_string(&settings)?;
    let loaded: PilotSettings = serde_json::from_str(&json)?;
    assert_eq!(loaded, settings);
    Ok(())
}

#[test]
fn thinking_precedence_is_issue_then_entry_then_workspace() {
    let mut entry = PilotProvider::new(ProviderId::Codex);
    entry.thinking = Some(level("reasoning_effort", "high"));
    let mut settings = PilotSettings {
        providers: vec![entry.clone(), PilotProvider::new(ProviderId::Claude)],
        ..PilotSettings::default()
    };
    settings
        .issue_thinking
        .insert(9, level("reasoning_effort", "low"));
    assert_eq!(
        settings.thinking_for(9, &entry, &[]),
        Some(level("reasoning_effort", "low"))
    );
    assert_eq!(
        settings.thinking_for(1, &entry, &[]),
        Some(level("reasoning_effort", "high"))
    );
    let plain = PilotProvider::new(ProviderId::Claude);
    assert_eq!(settings.thinking_for(1, &plain, &[]), None);
    // An override entry keeps its own level and still goes first.
    let mut chosen = plain;
    chosen.thinking = Some(level("effort", "max"));
    settings.issue_overrides.insert(1, chosen.clone());
    let first = settings.providers_for(1).into_iter().next();
    assert_eq!(first.as_ref(), Some(&chosen));
    assert_eq!(
        first.and_then(|e| settings.thinking_for(1, &e, &[])),
        Some(level("effort", "max"))
    );
}
