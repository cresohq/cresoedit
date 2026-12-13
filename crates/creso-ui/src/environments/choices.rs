//! What the status bar menu and Quick Open (`>Environment`) offer. Both entry points list the
//! same choices and run them through the same workspace handler.

use creso_projects::environments::EnvironmentSet;

/// Something the user can pick from the environment menu or Quick Open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum EnvironmentChoice {
    /// Activate the environment with this id, or return to the inherited variables (`None`).
    Select(Option<String>),
    /// Create an environment and edit it in Settings → Environments.
    New,
    /// Import a `.env` file as a new environment.
    ImportDotEnv,
    /// Open Settings → Environments.
    Manage,
}

/// One entry of the status bar menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MenuEntry {
    pub(crate) label: String,
    pub(crate) checked: bool,
    pub(crate) choice: EnvironmentChoice,
}

/// Label suffix of production environments in menus.
const PRODUCTION_MARK: &str = " ⚠";

/// Label of the "no environment" choice.
pub(crate) const NONE_LABEL: &str = "None (inherited variables)";

/// Status bar menu: every environment (the active one checked), None, then New Environment,
/// Import .env and Manage Environments. `None` marks where a separator goes.
pub(crate) fn menu_entries(set: &EnvironmentSet) -> Vec<Option<MenuEntry>> {
    let mut entries: Vec<Option<MenuEntry>> = set
        .environments
        .iter()
        .map(|env| {
            Some(MenuEntry {
                label: env_label(&env.name, env.is_production()),
                checked: set.active.as_deref() == Some(env.id.as_str()),
                choice: EnvironmentChoice::Select(Some(env.id.clone())),
            })
        })
        .collect();
    entries.push(Some(MenuEntry {
        label: NONE_LABEL.to_owned(),
        checked: set.active_environment().is_none(),
        choice: EnvironmentChoice::Select(None),
    }));
    entries.push(None);
    entries.extend(actions().into_iter().map(|(label, choice)| {
        Some(MenuEntry {
            label: label.to_owned(),
            checked: false,
            choice,
        })
    }));
    entries
}

/// Quick Open entries (`Environment: …`) whose label contains every word of `filter` (the text
/// after `>`); the active environment is marked with `✓`.
pub(crate) fn quick_open_entries(
    set: &EnvironmentSet,
    filter: &str,
) -> Vec<(String, EnvironmentChoice)> {
    let words: Vec<String> = filter.split_whitespace().map(str::to_lowercase).collect();
    let switch = set.environments.iter().map(|env| {
        let mark = if set.active.as_deref() == Some(env.id.as_str()) {
            "✓ "
        } else {
            ""
        };
        (
            format!(
                "Environment: {mark}Use {}",
                env_label(&env.name, env.is_production())
            ),
            EnvironmentChoice::Select(Some(env.id.clone())),
        )
    });
    let none = (!set.is_empty()).then(|| {
        let mark = if set.active_environment().is_none() {
            "✓ "
        } else {
            ""
        };
        (
            format!("Environment: {mark}Use {NONE_LABEL}"),
            EnvironmentChoice::Select(None),
        )
    });
    let actions = actions()
        .into_iter()
        .map(|(label, choice)| (format!("Environment: {label}"), choice));
    switch
        .chain(none)
        .chain(actions)
        .filter(|(label, _)| {
            let label = label.to_lowercase();
            words.iter().all(|word| label.contains(word.as_str()))
        })
        .collect()
}

const fn actions() -> [(&'static str, EnvironmentChoice); 3] {
    [
        ("New Environment", EnvironmentChoice::New),
        ("Import .env…", EnvironmentChoice::ImportDotEnv),
        ("Manage Environments…", EnvironmentChoice::Manage),
    ]
}

fn env_label(name: &str, production: bool) -> String {
    if production {
        format!("{name}{PRODUCTION_MARK}")
    } else {
        name.to_owned()
    }
}

#[cfg(test)]
mod tests;
