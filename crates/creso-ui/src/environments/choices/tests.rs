use creso_projects::environments::{EnvVar, EnvironmentSet};

use super::*;

fn sample() -> (EnvironmentSet, String, String) {
    let mut set = EnvironmentSet::default();
    let staging = set.add_with_vars("Staging", vec![EnvVar::new("A", "1")]);
    let prod = set.add("Production");
    (set, staging, prod)
}

fn labels(entries: &[Option<MenuEntry>]) -> Vec<String> {
    entries
        .iter()
        .map(|entry| {
            entry.as_ref().map_or_else(
                || "---".to_owned(),
                |entry| {
                    let check = if entry.checked { "[x] " } else { "" };
                    format!("{check}{}", entry.label)
                },
            )
        })
        .collect()
}

#[test]
fn status_menu_checks_the_current_choice() {
    let (mut set, staging, _) = sample();
    assert_eq!(
        labels(&menu_entries(&set)),
        vec![
            "Staging",
            "Production ⚠",
            "[x] None (inherited variables)",
            "---",
            "New Environment",
            "Import .env…",
            "Manage Environments…",
        ]
    );
    set.select(Some(&staging)).ok();
    let entries = menu_entries(&set);
    assert_eq!(
        labels(&entries).first().map(String::as_str),
        Some("[x] Staging")
    );
    assert_eq!(
        entries
            .first()
            .and_then(|entry| entry.as_ref())
            .map(|entry| &entry.choice),
        Some(&EnvironmentChoice::Select(Some(staging)))
    );
}

#[test]
fn quick_open_lists_switches_and_actions_and_filters() {
    let (mut set, _, prod) = sample();
    set.select(Some(&prod)).ok();
    let all: Vec<String> = quick_open_entries(&set, "")
        .into_iter()
        .map(|(label, _)| label)
        .collect();
    assert_eq!(
        all,
        vec![
            "Environment: Use Staging",
            "Environment: ✓ Use Production ⚠",
            "Environment: Use None (inherited variables)",
            "Environment: New Environment",
            "Environment: Import .env…",
            "Environment: Manage Environments…",
        ]
    );
    let filtered = quick_open_entries(&set, "env stag");
    assert_eq!(filtered.len(), 1);
    assert_eq!(
        filtered.first().map(|(_, choice)| choice.clone()),
        set.environments
            .first()
            .map(|env| EnvironmentChoice::Select(Some(env.id.clone())))
    );
    assert_eq!(quick_open_entries(&set, "none").len(), 1);
    assert_eq!(quick_open_entries(&set, "git"), Vec::new());
}

#[test]
fn without_environments_only_actions_are_offered() {
    let set = EnvironmentSet::default();
    let entries: Vec<EnvironmentChoice> = quick_open_entries(&set, "environment")
        .into_iter()
        .map(|(_, choice)| choice)
        .collect();
    assert_eq!(
        entries,
        vec![
            EnvironmentChoice::New,
            EnvironmentChoice::ImportDotEnv,
            EnvironmentChoice::Manage,
        ]
    );
}
