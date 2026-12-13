use super::*;

fn no_vars() -> Vec<(String, String)> {
    Vec::new()
}

fn pair(key: &str, value: &str) -> (String, String) {
    (key.to_owned(), value.to_owned())
}

fn staging_and_prod() -> (EnvironmentSet, String, String) {
    let mut set = EnvironmentSet::default();
    let staging = set.add_with_vars(
        "Staging",
        vec![
            EnvVar::new("API_URL", "https://staging"),
            EnvVar::secret("TOKEN", "s3cret"),
        ],
    );
    let prod = set.add_with_vars("Production", vec![EnvVar::new("API_URL", "https://prod")]);
    (set, staging, prod)
}

#[test]
fn precedence_is_inherited_then_environment_then_task() {
    let (mut set, staging, _) = staging_and_prod();
    // Inherited only.
    assert_eq!(set.launch_vars(LaunchTarget::Task), no_vars());
    set.select(Some(&staging)).ok();
    let env = set.launch_vars(LaunchTarget::Task);
    assert_eq!(
        env,
        vec![pair("API_URL", "https://staging"), pair("TOKEN", "s3cret")]
    );
    // The task's own variables win over the environment.
    let task = vec![pair("API_URL", "http://localhost"), pair("PORT", "3000")];
    assert_eq!(
        merge_env(&env, &task),
        vec![
            pair("API_URL", "http://localhost"),
            pair("TOKEN", "s3cret"),
            pair("PORT", "3000"),
        ]
    );
}

#[test]
fn targets_default_to_terminals_and_tasks_and_agents_need_opt_in() -> Result<(), &'static str> {
    let (mut set, staging, _) = staging_and_prod();
    set.select(Some(&staging)).ok();
    assert_eq!(set.launch_vars(LaunchTarget::Terminal).len(), 2);
    assert_eq!(set.launch_vars(LaunchTarget::Task).len(), 2);
    assert_eq!(set.launch_vars(LaunchTarget::Agent), no_vars());

    let mut env = set.get(&staging).cloned().ok_or("missing")?;
    env.targets = LaunchTargets {
        terminals: false,
        tasks: true,
        agents: true,
    };
    assert_eq!(set.update(env), Ok(()));
    assert_eq!(set.launch_vars(LaunchTarget::Terminal), no_vars());
    assert_eq!(set.launch_vars(LaunchTarget::Agent).len(), 2);
    Ok(())
}

#[test]
fn switching_selects_none_and_rejects_unknown() {
    let (mut set, staging, prod) = staging_and_prod();
    assert_eq!(set.select(Some(&prod)), Ok(()));
    assert_eq!(
        set.active_environment().map(|e| e.name.as_str()),
        Some("Production")
    );
    assert_eq!(set.select(Some(&staging)), Ok(()));
    assert_eq!(set.select(Some("env-99")), Err(EnvironmentError::Unknown));
    assert_eq!(set.active.as_deref(), Some(staging.as_str()));
    assert_eq!(set.select(None), Ok(()));
    assert!(set.active_environment().is_none());
}

#[test]
fn production_needs_confirmation_only_when_switching_to_it() {
    let (mut set, staging, prod) = staging_and_prod();
    assert!(set.switch_needs_confirmation(Some(&prod)));
    assert!(!set.switch_needs_confirmation(Some(&staging)));
    assert!(!set.switch_needs_confirmation(None));
    set.select(Some(&prod)).ok();
    assert!(!set.switch_needs_confirmation(Some(&prod)));
    assert!(is_production_name("prod-eu"));
    assert!(is_production_name("Live (PROD)"));
    assert!(!is_production_name("Products"));
    assert!(!is_production_name("Staging"));
}

#[test]
fn add_duplicate_and_remove_keep_names_unique() {
    let (mut set, staging, _) = staging_and_prod();
    assert_eq!(set.unique_name("staging"), "staging 2");
    assert_eq!(set.unique_name("  "), "Environment");
    let copy = set.duplicate(&staging).unwrap_or_default();
    let names: Vec<&str> = set.environments.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["Staging", "Staging copy", "Production"]);
    assert_eq!(set.get(&copy).map(|e| e.vars.len()), Some(2));
    assert_ne!(copy, staging);

    set.select(Some(&copy)).ok();
    assert_eq!(set.remove(&copy), Ok(()));
    assert!(set.active.is_none());
    assert_eq!(set.remove(&copy), Err(EnvironmentError::Unknown));
    // New ids follow the highest one in use.
    assert_eq!(set.add("Dev"), "env-3");
}

#[test]
fn update_rejects_invalid_input() -> Result<(), &'static str> {
    let (mut set, staging, _) = staging_and_prod();
    let base = set.get(&staging).cloned().ok_or("missing")?;
    let with = |f: fn(&mut Environment)| {
        let mut env = base.clone();
        f(&mut env);
        env
    };
    assert_eq!(
        set.update(with(|e| e.name = " ".into())),
        Err(EnvironmentError::EmptyName)
    );
    assert_eq!(
        set.update(with(|e| e.name = "production".into())),
        Err(EnvironmentError::DuplicateName("production".into()))
    );
    assert_eq!(
        set.update(with(|e| e.vars.push(EnvVar::new("1BAD", "x")))),
        Err(EnvironmentError::InvalidKey("1BAD".into()))
    );
    assert_eq!(
        set.update(with(|e| e.vars.push(EnvVar::new("API_URL", "x")))),
        Err(EnvironmentError::DuplicateKey("API_URL".into()))
    );
    assert_eq!(
        set.update(with(|e| e.vars.push(EnvVar::new("NUL", "a\0b")))),
        Err(EnvironmentError::InvalidValue("NUL".into()))
    );
    assert_eq!(
        set.update(with(|e| e.color = "red".into())),
        Err(EnvironmentError::InvalidColor("red".into()))
    );
    // Keys and names are trimmed before validation.
    assert_eq!(
        set.update(with(|e| {
            e.name = " QA ".into();
            e.vars.push(EnvVar::new(" PORT ", "1"));
        })),
        Ok(())
    );
    assert_eq!(set.get(&staging).map(|e| e.name.as_str()), Some("QA"));
    Ok(())
}

#[test]
fn secret_values_are_redacted_from_debug_output() {
    let text = format!("{:?}", EnvVar::secret("TOKEN", "hunter2"));
    assert!(!text.contains("hunter2"));
    assert!(text.contains("<redacted>"));
    assert!(format!("{:?}", EnvVar::new("A", "visible")).contains("visible"));
}

#[test]
fn keys_colors_and_secret_hints() {
    assert!(is_valid_env_key("_A1"));
    assert!(!is_valid_env_key(""));
    assert!(!is_valid_env_key("A-B"));
    assert!(!is_valid_env_key("Ä"));
    assert_eq!(parse_hex_color("#ff0080"), Some([255, 0, 128]));
    assert_eq!(parse_hex_color("#ff008"), None);
    assert!(looks_secret("STRIPE_API_KEY"));
    assert!(looks_secret("db_password"));
    assert!(!looks_secret("API_URL"));
}
