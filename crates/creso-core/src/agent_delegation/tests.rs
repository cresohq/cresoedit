use super::{
    AgentDelegationSettings, DEFAULT_TIMEOUT_MINUTES, DelegationRole, DelegationTarget,
    MAX_PARALLEL_LIMIT, normalize_role,
};
use crate::thinking::ThinkingLevel;

fn level(option: &str, value: &str) -> ThinkingLevel {
    ThinkingLevel {
        option: option.to_owned(),
        value: value.to_owned(),
    }
}

#[test]
fn defaults_are_off_and_inactive() {
    let settings = AgentDelegationSettings::default();
    assert!(!settings.enabled);
    assert!(!settings.is_active());
    assert!(settings.is_default());
    assert_eq!(
        settings.timeout_secs(),
        u64::from(DEFAULT_TIMEOUT_MINUTES) * 60
    );
}

#[test]
fn active_needs_switch_and_a_target() {
    let mut settings = AgentDelegationSettings {
        enabled: true,
        ..AgentDelegationSettings::default()
    };
    assert!(!settings.is_active());
    assert!(settings.add_target(DelegationTarget::new("cursor", None)));
    assert!(settings.is_active());
    for target in &mut settings.targets {
        target.enabled = false;
    }
    assert!(!settings.is_active());
    assert!(settings.add_target(DelegationTarget::new("claude", None)));
    assert!(settings.is_active());
    settings.enabled = false;
    assert!(!settings.is_active());
}

#[test]
fn legacy_config_and_builtin_roles() -> Result<(), Box<dyn std::error::Error>> {
    let settings: AgentDelegationSettings = toml::from_str(
        r#"
        enabled = true
        [[targets]]
        provider = "codex"
        roles = ["audit"]
    "#,
    )?;
    assert!(settings.is_active());
    assert!(settings.wake_on_finish);
    assert_eq!(settings.roles, Vec::<DelegationRole>::new());
    assert_eq!(settings.role("audit").description, "");
    assert!(!settings.role("audit").read_only);
    let target = settings.targets.first().ok_or("missing target")?;
    assert_eq!(
        settings.target_roles(target).last(),
        Some(("audit", "", false))
    );
    for name in ["review", "explore", "implement", "fast", "docs"] {
        let role = settings.role(name);
        assert_eq!(role.read_only, matches!(name, "review" | "explore"));
        assert_ne!(role.description, "");
    }
    Ok(())
}

#[test]
fn custom_roles_follow_renames_and_deletion_even_on_disabled_targets()
-> Result<(), Box<dyn std::error::Error>> {
    let mut settings: AgentDelegationSettings = toml::from_str(
        r#"
        wake_on_finish = false
        [[roles]]
        name = "Review"
        description = "Ignored"
        [[roles]]
        name = "Audit"
        description = "Inspect logs"
        read_only = true
        [[targets]]
        provider = "codex"
        roles = ["audit", "inspect", "review"]
        [[targets]]
        provider = "claude"
        enabled = false
        roles = ["audit"]
    "#,
    )?;
    settings.sanitize();
    assert!(!settings.wake_on_finish);
    assert_eq!(settings.roles.len(), 1);
    assert!(settings.role("review").read_only);
    assert!(settings.role("audit").read_only);
    let target = settings.targets.first().ok_or("missing target")?;
    assert_eq!(
        settings.target_roles(target).count(),
        super::BUILTIN_ROLES.len() + 2
    );
    let role = DelegationRole {
        name: "inspect".into(),
        description: "Search\nlogs".into(),
        read_only: false,
    };
    assert!(settings.save_role(Some("missing"), role.clone()).is_err());
    settings.save_role(Some("audit"), role.clone())?;
    assert!(settings.save_role(None, role).is_err());
    assert_eq!(settings.role("inspect").description, "Search logs");
    assert!(!settings.role("inspect").read_only);
    for target in &settings.targets {
        assert_eq!(
            target.roles.iter().filter(|tag| *tag == "inspect").count(),
            1
        );
    }
    settings.remove_role("inspect");
    settings.remove_role("review");
    assert_eq!(settings.roles, Vec::<DelegationRole>::new());
    assert_eq!(
        settings.targets.first().map(|t| t.roles.join(",")),
        Some("review".into())
    );
    assert!(
        settings
            .targets
            .last()
            .is_some_and(|t| !t.enabled && t.roles.is_empty())
    );
    Ok(())
}

#[test]
fn add_target_rejects_duplicates_and_empty_providers() {
    let mut settings = AgentDelegationSettings::default();
    assert!(settings.add_target(DelegationTarget::new("Claude ", Some("work"))));
    assert!(!settings.add_target(DelegationTarget::new("claude", Some("work"))));
    assert!(settings.add_target(DelegationTarget::new("claude", Some("personal"))));
    assert!(!settings.add_target(DelegationTarget::new("  ", None)));
    let mut with_model = DelegationTarget::new("claude", Some("work"));
    with_model.model = Some(String::from("haiku"));
    assert!(settings.add_target(with_model.clone()));
    assert_eq!(settings.targets.len(), 3);
    // The same account and model counts once per effort.
    with_model.effort = Some(level("effort", "low"));
    assert!(settings.add_target(with_model.clone()));
    assert!(!settings.add_target(with_model.clone()));
    with_model.effort = Some(level("effort", " high "));
    assert!(settings.add_target(with_model));
    settings.sanitize();
    assert_eq!(settings.targets.len(), 5);
    assert_eq!(
        settings.targets.first().map(|t| t.provider.as_str()),
        Some("claude")
    );
}

#[test]
fn sanitize_clamps_limits_and_cleans_targets() {
    let mut settings = AgentDelegationSettings {
        enabled: true,
        targets: vec![
            DelegationTarget {
                enabled: true,
                provider: String::from("Codex"),
                profile: Some(String::from("  ")),
                model: Some(String::from(" gpt-5 ")),
                roles: vec![
                    String::from(" Review "),
                    String::from("review"),
                    String::from("!!"),
                ],
                effort: Some(level(" effort ", "  ")),
            },
            DelegationTarget::new("codex", None),
            DelegationTarget::new("", None),
        ],
        max_parallel: 99,
        timeout_minutes: 7,
        ..AgentDelegationSettings::default()
    };
    settings.sanitize();
    assert_eq!(settings.max_parallel, MAX_PARALLEL_LIMIT);
    assert_eq!(settings.timeout_minutes, 10);
    assert_eq!(settings.targets.len(), 2);
    let first = settings.targets.first();
    assert_eq!(first.map(|t| t.provider.as_str()), Some("codex"));
    assert_eq!(first.and_then(|t| t.profile.clone()), None);
    assert_eq!(first.and_then(|t| t.model.as_deref()), Some("gpt-5"));
    assert_eq!(first.and_then(|t| t.effort.clone()), None);
    assert_eq!(
        first.map(|t| t.roles.clone()),
        Some(vec![String::from("review")])
    );

    settings.max_parallel = 0;
    settings.timeout_minutes = 10_000;
    settings.sanitize();
    assert_eq!(settings.max_parallel, 1);
    assert_eq!(settings.timeout_minutes, 60);
}

#[test]
fn timeout_steps_move_and_stop_at_the_ends() {
    let mut settings = AgentDelegationSettings::default();
    assert_eq!(settings.step_timeout(true), 20);
    assert_eq!(settings.step_timeout(false), 10);
    settings.timeout_minutes = 2;
    assert_eq!(settings.step_timeout(false), 2);
    settings.timeout_minutes = 60;
    assert_eq!(settings.step_timeout(true), 60);
}

#[test]
fn roles_toggle_and_normalize() {
    let mut target = DelegationTarget::new("cursor", None);
    assert!(target.toggle_role("Fast"));
    assert_eq!(target.roles, vec![String::from("fast")]);
    assert!(!target.toggle_role("fast"));
    assert_eq!(target.roles, Vec::<String>::new());
    assert!(!target.toggle_role("  "));
    assert_eq!(
        normalize_role(" Code Review "),
        Some(String::from("codereview"))
    );
    assert_eq!(normalize_role("##"), None);
}

#[test]
fn round_trips_through_toml() -> Result<(), Box<dyn std::error::Error>> {
    let mut settings = AgentDelegationSettings {
        enabled: true,
        ..AgentDelegationSettings::default()
    };
    let mut target = DelegationTarget::new("claude", Some("work"));
    target.model = Some(String::from("haiku"));
    target.roles = vec![String::from("fast")];
    settings.add_target(target.clone());
    // Existing files have no effort, and it is only written when set.
    assert!(!toml::to_string(&settings)?.contains("effort"));
    target.effort = Some(level("effort", "high"));
    settings.add_target(target);
    let text = toml::to_string(&settings)?;
    let loaded: AgentDelegationSettings = toml::from_str(&text)?;
    assert_eq!(loaded, settings);
    let partial: AgentDelegationSettings = toml::from_str("enabled = true")?;
    assert!(partial.enabled);
    assert_eq!(
        partial.max_parallel,
        AgentDelegationSettings::default().max_parallel
    );
    Ok(())
}
