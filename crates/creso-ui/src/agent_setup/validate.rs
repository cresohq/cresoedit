//! Checks one proposed change against the current state and turns it into a dialog row.
//!
//! Pure: everything comes from the [`SetupContext`]. Settings, keybindings, and extensions are
//! checked here; list items (snippets, skills, accounts, tasks, routines) and the Pilot in
//! [`items`].

mod items;
pub(crate) mod mcp_server;

pub(crate) use items::describe_routine;

use creso_agents::creso_mcp::setup::{ChangeRequest, ExtensionAction};
use creso_core::KeymapPreset;
use creso_core::agent_settings::{change_setting, setting_key, setting_value, values_match};
use creso_extensions::addons::settings::SettingType;
use serde_json::Value;

use super::context::SetupContext;
use super::plan::{ConfigEdit, Edit, PlannedChange};

/// The dialog row of `request`, or why it cannot be proposed.
pub(crate) fn validate(
    request: &ChangeRequest,
    ctx: &SetupContext,
) -> Result<PlannedChange, String> {
    match request {
        ChangeRequest::Setting { key, value } => setting(key, value, ctx),
        ChangeRequest::KeymapPreset { preset } => keymap_preset(preset, ctx),
        ChangeRequest::Keybinding { action, keys } => keybinding(action, keys.as_deref(), ctx),
        ChangeRequest::Extension { id, action } => extension(id, *action, ctx),
        ChangeRequest::ExtensionSetting { id, key, value } => {
            extension_setting(id, key, value.as_ref(), ctx)
        }
        ChangeRequest::Snippet { .. } => items::snippet(request, ctx),
        ChangeRequest::Skill { action, name, text } => items::skill(*action, name, text, ctx),
        ChangeRequest::AgentProfile { .. } => items::profile(request, ctx),
        ChangeRequest::Task { .. } => items::task(request, ctx),
        ChangeRequest::Routine { .. } => items::routine(request, ctx),
        ChangeRequest::Pilot { key, value } => items::pilot(key, value, ctx),
        ChangeRequest::McpServer {
            key,
            command,
            args,
            env,
            scope,
        } => {
            if let Some(refusal) = &ctx.mcp_refusal {
                return Err(refusal.clone());
            }
            mcp_server::mcp_server(
                &mcp_server::McpServerRequest {
                    key,
                    command,
                    args,
                    env,
                    scope: *scope,
                },
                ctx,
            )
        }
    }
}

/// A value as the dialog shows it: strings without quotes, the rest as compact JSON.
pub(crate) fn show(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => String::from("(none)"),
        other => other.to_string(),
    }
}

const fn row(
    area: &'static str,
    title: String,
    old: Option<String>,
    new: String,
    edit: Edit,
) -> PlannedChange {
    PlannedChange {
        area,
        title,
        old,
        new,
        note: None,
        edit,
    }
}

fn setting(key: &str, value: &Value, ctx: &SetupContext) -> Result<PlannedChange, String> {
    // Agents often name a key with the section `get_settings` grouped it under.
    let key = setting_key(key);
    change_setting(&ctx.config, key, value)?;
    if key == "theme_id"
        && let Some(theme) = value.as_str()
        && !ctx.theme_ids.iter().any(|known| known == theme)
    {
        return Err(format!(
            "Unknown theme `{theme}`. Themes: {}.",
            ctx.theme_ids.join(", ")
        ));
    }
    let old = setting_value(&ctx.config, key);
    let mut change = row(
        "Setting",
        key.to_owned(),
        old.as_ref().map(show),
        show(value),
        Edit::Config(ConfigEdit::Setting {
            key: key.to_owned(),
            value: value.clone(),
        }),
    );
    if old.is_some_and(|old| values_match(&old, value)) {
        change.note = Some(String::from("Already set to this value."));
    }
    Ok(change)
}

fn keymap_preset(preset: &str, ctx: &SetupContext) -> Result<PlannedChange, String> {
    let parsed: KeymapPreset =
        serde_json::from_value(Value::String(preset.trim().to_ascii_lowercase()))
            .map_err(|_| format!("Unknown keymap preset `{preset}`: use default or emacs."))?;
    Ok(row(
        "Keyboard shortcut",
        String::from("Keymap preset"),
        Some(ctx.config.keymap_preset.display_name().to_owned()),
        parsed.display_name().to_owned(),
        Edit::Config(ConfigEdit::KeymapPreset(parsed)),
    ))
}

fn keybinding(
    action: &str,
    keys: Option<&[String]>,
    ctx: &SetupContext,
) -> Result<PlannedChange, String> {
    if !ctx.shortcut_ids.contains(&action) {
        return Err(format!(
            "Unknown shortcut action `{action}`. Call get_settings with section `keybindings` for the ids."
        ));
    }
    for key in keys.unwrap_or_default() {
        if key.split_whitespace().any(|part| !(ctx.keystroke_ok)(part)) {
            return Err(format!(
                "`{key}` is not a keystroke (write keys like `cmd-shift-p` or `ctrl-k ctrl-s`)."
            ));
        }
    }
    let describe = |keys: Option<&[String]>| match keys {
        None => String::from("default keys"),
        Some([]) => String::from("unbound"),
        Some(keys) => keys.join(", "),
    };
    let old = ctx.config.keybindings.get(action).map(Vec::as_slice);
    Ok(row(
        "Keyboard shortcut",
        action.to_owned(),
        Some(describe(old)),
        describe(keys),
        Edit::Config(ConfigEdit::Keybinding {
            action: action.to_owned(),
            keys: keys.map(<[String]>::to_vec),
        }),
    ))
}

fn extension(
    id: &str,
    action: ExtensionAction,
    ctx: &SetupContext,
) -> Result<PlannedChange, String> {
    let installed = ctx.installed.iter().find(|entry| entry.id == id);
    let edit = Edit::Extension {
        id: id.to_owned(),
        action,
    };
    if action == ExtensionAction::Install {
        let catalog = ctx.catalog.as_ref().ok_or(
            "The extension catalog is not loaded yet. Ask the user to open the Extensions sidebar, then propose again.",
        )?;
        let entry = catalog
            .iter()
            .find(|entry| entry.id == id)
            .ok_or_else(|| format!("`{id}` is not in the official extension catalog."))?;
        if !entry.compatible {
            return Err(format!(
                "`{id}` has no version for this CresoEdit or computer."
            ));
        }
        let mut change = row(
            "Extension",
            format!("{} ({id})", entry.name),
            installed.map(|_| String::from("installed")),
            format!("install {}", entry.version),
            edit,
        );
        if entry.native {
            change.note = Some(String::from(
                "Native extension: it runs as a program with your user permissions.",
            ));
        }
        return Ok(change);
    }
    let installed = installed.ok_or_else(|| format!("`{id}` is not installed."))?;
    let state = |enabled: bool| String::from(if enabled { "enabled" } else { "disabled" });
    let new = match action {
        ExtensionAction::Uninstall => String::from("removed (with its settings and secrets)"),
        ExtensionAction::Enable => state(true),
        ExtensionAction::Disable | ExtensionAction::Install => state(false),
    };
    Ok(row(
        "Extension",
        format!("{} ({id})", installed.name),
        Some(state(installed.enabled)),
        new,
        edit,
    ))
}

fn extension_setting(
    id: &str,
    key: &str,
    value: Option<&Value>,
    ctx: &SetupContext,
) -> Result<PlannedChange, String> {
    let installed = ctx
        .installed
        .iter()
        .find(|entry| entry.id == id)
        .ok_or_else(|| format!("`{id}` is not installed."))?;
    let setting = installed
        .settings
        .iter()
        .find(|setting| setting.id == key)
        .ok_or_else(|| format!("`{id}` has no setting `{key}`."))?;
    if setting.kind == SettingType::Secret {
        return Err(format!(
            "`{key}` of `{id}` is a secret: only the user can enter it in Settings → Extensions."
        ));
    }
    if let Some(value) = value
        && !setting.accepts(value)
    {
        return Err(format!(
            "{} is not a valid value for `{key}` of `{id}`.",
            show(value)
        ));
    }
    let stored = ctx
        .config
        .extension_settings
        .global(id)
        .and_then(|values| values.get(key))
        .or(setting.default.as_ref());
    Ok(row(
        "Extension",
        format!("{} → {}", installed.name, setting.title),
        Some(stored.map_or_else(|| String::from("(default)"), show)),
        value.map_or_else(|| String::from("(default)"), show),
        Edit::Config(ConfigEdit::ExtensionSetting {
            id: id.to_owned(),
            key: key.to_owned(),
            value: value.cloned(),
        }),
    ))
}
