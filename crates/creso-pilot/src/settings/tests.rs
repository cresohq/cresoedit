use creso_agents::ProviderId;

use super::{EnvVar, FinishMode, MergedRemoteBranch, PilotProvider, PilotSettings, SLOT_ENV_VAR};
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
        [
            (String::from("CARGO_TARGET_DIR"), String::from("/p/target")),
            (String::from(SLOT_ENV_VAR), String::from("1")),
        ]
    );
}

#[test]
fn slot_env_expands_slot_and_a_user_slot_variable_wins() {
    let mut settings = PilotSettings {
        env: vec![EnvVar {
            key: String::from("CARGO_TARGET_DIR"),
            value: String::from("{project}/target/pilot-{slot}"),
        }],
        ..PilotSettings::default()
    };
    assert_eq!(
        settings.run_env_for_slot("/p", 3),
        [
            (
                String::from("CARGO_TARGET_DIR"),
                String::from("/p/target/pilot-3")
            ),
            (String::from(SLOT_ENV_VAR), String::from("3")),
        ]
    );
    settings.env.push(EnvVar {
        key: format!(" {SLOT_ENV_VAR} "),
        value: String::from("x{slot}"),
    });
    let env = settings.run_env_for_slot("/p", 2);
    assert_eq!(env.len(), 2);
    assert_eq!(
        env.last(),
        Some(&(String::from(SLOT_ENV_VAR), String::from("x2")))
    );
}

#[test]
fn max_parallel_is_clamped_and_old_files_run_one_issue() -> Result<(), serde_json::Error> {
    let old: PilotSettings = serde_json::from_str("{}")?;
    assert_eq!(old.max_parallel(), 1);
    assert_eq!(old.template, None);
    for (stored, used) in [(0, 1), (1, 1), (3, 3), (4, 4), (9, 4)] {
        let settings = PilotSettings {
            max_parallel: stored,
            ..PilotSettings::default()
        };
        assert_eq!(settings.max_parallel(), used);
    }
    Ok(())
}

#[test]
fn old_provider_lists_get_their_position_as_priority() -> Result<(), serde_json::Error> {
    let old: PilotSettings = serde_json::from_str(
        r#"{"providers":[{"provider":"claude"},{"provider":"codex","priority":0},{"provider":"claude","model":"x"}],"issue_overrides":{"7":{"provider":"codex"}}}"#,
    )?;
    let priorities: Vec<u8> = old.providers.iter().map(|p| p.priority).collect();
    assert_eq!(priorities, [0, 0, 2]);
    // Sorted by priority, list order kept within a priority.
    assert_eq!(
        old.providers.get(1).map(|p| p.provider),
        Some(ProviderId::Codex)
    );
    assert_eq!(old.issue_overrides.get(&7).map(|p| p.priority), Some(0));
    // After a save the priorities are explicit and a reload keeps them.
    let json = serde_json::to_string(&old)?;
    assert!(json.contains("\"priority\":2"));
    let reloaded: PilotSettings = serde_json::from_str(&json)?;
    assert_eq!(reloaded, old);
    assert_eq!(old.next_priority(), 3);
    assert_eq!(PilotSettings::default().next_priority(), 0);
    Ok(())
}

#[test]
fn an_override_is_tried_first_and_the_list_keeps_its_groups() {
    let entry = |provider, priority| PilotProvider {
        priority,
        ..PilotProvider::new(provider)
    };
    let mut settings = PilotSettings {
        providers: vec![entry(ProviderId::Codex, 0), entry(ProviderId::Claude, 0)],
        ..PilotSettings::default()
    };
    settings
        .issue_overrides
        .insert(4, entry(ProviderId::Claude, 5));
    let order: Vec<_> = settings
        .providers_for(4)
        .iter()
        .map(|p| (p.provider, p.priority))
        .collect();
    assert_eq!(order, [(ProviderId::Claude, 0), (ProviderId::Codex, 1)]);
    let plain: Vec<_> = settings
        .providers_for(5)
        .iter()
        .map(|p| p.priority)
        .collect();
    assert_eq!(plain, [0, 0]);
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

#[cfg(windows)]
#[test]
fn slot_target_accepts_a_verbatim_project_path() {
    let settings = PilotSettings {
        env: vec![EnvVar {
            key: "CARGO_TARGET_DIR".into(),
            value: String::from("{project}/target/pilot-{slot}"),
        }],
        ..PilotSettings::default()
    };
    for number in [1, 2] {
        let vars = settings.run_env_for_slot(r"\\?\C:\Pilot project", number);
        let expected = format!(r"C:\Pilot project/target/pilot-{number}");
        assert!(vars.contains(&("CARGO_TARGET_DIR".into(), expected)));
    }
}

#[test]
fn gate_variable_follows_the_setting() {
    let script = std::path::Path::new("/state/pilot/creso-pilot-gate");
    let gate = |settings: &PilotSettings| {
        settings
            .run_env_with_gate("/p", 2, script)
            .into_iter()
            .find(|(key, _)| key == crate::GATE_ENV_VAR)
            .map(|(_, value)| value)
    };
    let on = PilotSettings::default();
    assert!(on.checks_one_at_a_time);
    assert_eq!(gate(&on).as_deref(), Some("/state/pilot/creso-pilot-gate"));
    let off = PilotSettings {
        checks_one_at_a_time: false,
        ..PilotSettings::default()
    };
    assert_eq!(gate(&off), None);
    let own = PilotSettings {
        env: vec![EnvVar {
            key: String::from("CRESO_PILOT_GATE"),
            value: String::from("/mine"),
        }],
        ..PilotSettings::default()
    };
    assert_eq!(gate(&own).as_deref(), Some("/mine"));
}

#[test]
fn settings_without_the_gate_field_turn_it_on() -> Result<(), serde_json::Error> {
    let settings: PilotSettings = serde_json::from_str(r#"{"max_parallel": 4}"#)?;
    assert!(settings.checks_one_at_a_time);
    Ok(())
}

#[test]
fn remote_branch_deletion_defaults_on_and_survives_a_reload() -> Result<(), serde_json::Error> {
    let delete = MergedRemoteBranch::Delete;
    assert_eq!(PilotSettings::default().merged_remote_branch, delete);
    let old: PilotSettings = serde_json::from_str(r#"{"finish":"merge_into_base"}"#)?;
    assert_eq!(old.merged_remote_branch, delete);
    let off = PilotSettings {
        merged_remote_branch: MergedRemoteBranch::Keep,
        ..PilotSettings::default()
    };
    let json = serde_json::to_string(&off)?;
    assert!(json.contains(r#""merged_remote_branch":"keep""#));
    let reloaded: PilotSettings = serde_json::from_str(&json)?;
    assert_eq!(reloaded.merged_remote_branch, MergedRemoteBranch::Keep);
    Ok(())
}
