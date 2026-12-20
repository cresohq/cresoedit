//! Applying checked changes to the config, a snippet file, the task list, and the accounts.
//!
//! Pure functions; the state may have changed since the dialog opened, so every edit is checked
//! again and fails on its own without touching the others.

use std::path::Path;

use creso_agents::AgentProfilesConfig;
use creso_core::AppConfig;
use creso_core::agent_settings::change_setting;
use creso_projects::ProjectTask;
use creso_projects::tasks::validate_tasks;
use serde_json::{Map, Value};

use super::jsonc_object::{new_object, set_member};
use super::plan::{ConfigEdit, ProfileEdit, SnippetEdit, TaskEdit};

/// Applies `edit` to `config`.
pub(crate) fn apply_config(config: &mut AppConfig, edit: &ConfigEdit) -> Result<(), String> {
    match edit {
        ConfigEdit::Setting { key, value } => {
            *config = change_setting(config, key, value)?;
        }
        ConfigEdit::KeymapPreset(preset) => config.keymap_preset = *preset,
        ConfigEdit::Keybinding { action, keys } => match keys {
            Some(keys) => {
                config.keybindings.insert(action.clone(), keys.clone());
            }
            None => {
                config.keybindings.remove(action);
            }
        },
        ConfigEdit::ExtensionSetting { id, key, value } => {
            config.extension_settings.set_global(id, key, value.clone());
        }
        ConfigEdit::McpServer(server) => {
            creso_core::user_mcp::validate_save(&config.user_mcp_servers, None, server)
                .map_err(|err| err.to_string())?;
            config.user_mcp_servers.push(server.clone());
        }
        ConfigEdit::Skill {
            name,
            text,
            original,
        } => {
            config
                .prompt_skills
                .save(
                    name,
                    text.clone(),
                    original.as_ref().map(|(n, t)| (n.as_str(), t.as_str())),
                )
                .map_err(|err| err.to_string())?;
        }
    }
    Ok(())
}

/// The text of a user snippet file after `edit` (`current` is `None` for a new file). Only the
/// changed snippet is rewritten: comments, order, and the other snippets stay as they are.
pub(crate) fn apply_snippet(current: Option<&str>, edit: &SnippetEdit) -> Result<String, String> {
    let value = edit.entry.as_ref().map(|entry| {
        let mut snippet = Map::new();
        snippet.insert(String::from("prefix"), Value::String(entry.prefix.clone()));
        let body: Vec<Value> = entry
            .body
            .lines()
            .map(|line| Value::String(line.to_owned()))
            .collect();
        snippet.insert(String::from("body"), Value::Array(body));
        if let Some(description) = &entry.description {
            snippet.insert(
                String::from("description"),
                Value::String(description.clone()),
            );
        }
        Value::Object(snippet)
    });
    match (current.filter(|text| !text.trim().is_empty()), &value) {
        (None, Some(value)) => new_object(&edit.name, value),
        (None, None) => Err(format!("The snippet `{}` no longer exists.", edit.name)),
        (Some(text), value) => set_member(text, &edit.name, value.as_ref()).map_err(|err| {
            if value.is_none() && err.starts_with("There is no member") {
                format!("The snippet `{}` no longer exists.", edit.name)
            } else {
                format!("Could not change the snippet file: {err}")
            }
        }),
    }
}

/// The task list after `edit`.
pub(crate) fn apply_task(
    tasks: &[ProjectTask],
    edit: &TaskEdit,
) -> Result<Vec<ProjectTask>, String> {
    let mut next = tasks.to_vec();
    match &edit.replaces {
        Some(name) => {
            let slot = next
                .iter_mut()
                .find(|task| &task.name == name)
                .ok_or_else(|| format!("The task `{name}` was renamed or removed meanwhile."))?;
            *slot = edit.task.clone();
        }
        None => next.push(edit.task.clone()),
    }
    validate_tasks(&next).map_err(|err| err.to_string())?;
    Ok(next)
}

/// Applies an account change; profile folders of new accounts go under `profiles_root`.
pub(crate) fn apply_profile(
    profiles: &mut AgentProfilesConfig,
    edit: &ProfileEdit,
    profiles_root: &Path,
) -> Result<(), String> {
    match edit {
        ProfileEdit::Create { provider, label } => {
            // A new account is not signed in yet: the one in use stays active.
            let active = profiles.active_profiles.get(provider).cloned();
            profiles
                .add_isolated_profile(*provider, label, profiles_root)
                .map_err(|err| err.to_string())?;
            if let Some(active) = active {
                profiles.active_profiles.insert(*provider, active);
            }
        }
        ProfileEdit::Change {
            id,
            label,
            make_active,
        } => {
            let profile = profiles
                .profiles
                .iter_mut()
                .find(|profile| &profile.id == id)
                .ok_or_else(|| format!("The account `{id}` no longer exists."))?;
            if let Some(label) = label {
                profile.label.clone_from(label);
            }
            let provider = profile.provider;
            if *make_active {
                profiles
                    .set_active_profile(provider, id)
                    .map_err(|err| err.to_string())?;
            }
        }
    }
    Ok(())
}
