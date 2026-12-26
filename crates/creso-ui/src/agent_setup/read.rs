//! The answer of `get_settings`: config sections through `creso_core::agent_settings`, and the
//! sections that live elsewhere (shortcuts, extensions, accounts, tasks, routines, the Pilot,
//! snippets). Secrets and environment values are never included.

use creso_core::agent_settings::{SECTIONS, read_settings};
use creso_extensions::addons::settings::SettingType;
use creso_ui_shared::actions::ShortcutSpec;
use serde_json::{Map, Value, json};

use super::context::SetupContext;
use super::validate::describe_routine;

/// Sections read from somewhere else than `config.toml`.
pub(crate) const EXTRA_SECTIONS: &[&str] = &[
    "keybindings",
    "skills",
    "extensions",
    "agent_profiles",
    "tasks",
    "routines",
    "pilot",
    "snippets",
];

/// The `get_settings` answer for `section` (or the config `keys`, or every config section).
pub(crate) fn read(
    section: Option<&str>,
    keys: &[String],
    ctx: &SetupContext,
    shortcuts: &[&ShortcutSpec],
) -> Result<Value, String> {
    match section {
        Some("keybindings") => Ok(keybindings(ctx, shortcuts)),
        Some("skills") => Ok(skills(ctx)),
        Some("extensions") => Ok(extensions(ctx)),
        Some("agent_profiles") => Ok(profiles(ctx)),
        Some("tasks") => tasks(ctx),
        Some("routines") => routines(ctx),
        Some("pilot") => Ok(creso_pilot::agent_settings::agent_view(
            &ctx.pilot_settings()?,
        )),
        Some("snippets") => Ok(json!({ "user_snippets_by_language": ctx.disk.snippets })),
        Some(other) if !SECTIONS.iter().any(|known| known.id == other) => Err(format!(
            "Unknown section `{other}`. Sections: {}, {}.",
            SECTIONS
                .iter()
                .map(|known| known.id)
                .collect::<Vec<_>>()
                .join(", "),
            EXTRA_SECTIONS.join(", ")
        )),
        _ => read_settings(&ctx.config, section, keys),
    }
}

fn keybindings(ctx: &SetupContext, shortcuts: &[&ShortcutSpec]) -> Value {
    let actions: Vec<Value> = shortcuts
        .iter()
        .map(|spec| {
            let custom = ctx.config.keybindings.get(spec.id);
            json!({
                "id": spec.id,
                "category": spec.category.english(),
                "label": spec.label.english(),
                "default_keys": spec.default_keys,
                "custom_keys": custom,
            })
        })
        .collect();
    json!({
        "keymap_preset": ctx.config.keymap_preset,
        "actions": actions,
    })
}

fn skills(ctx: &SetupContext) -> Value {
    let skills: Map<String, Value> = ctx
        .config
        .prompt_skills
        .iter()
        .map(|(name, text)| (name.to_owned(), Value::String(text.to_owned())))
        .collect();
    Value::Object(skills)
}

fn extensions(ctx: &SetupContext) -> Value {
    let installed: Vec<Value> = ctx
        .installed
        .iter()
        .map(|addon| {
            let stored = ctx.config.extension_settings.global(&addon.id);
            let settings: Vec<Value> = addon
                .settings
                .iter()
                .map(|setting| {
                    let secret = setting.kind == SettingType::Secret;
                    let value = stored
                        .and_then(|values| values.get(&setting.id))
                        .or(setting.default.as_ref())
                        .filter(|_| !secret);
                    json!({
                        "key": setting.id,
                        "title": setting.title,
                        "type": format!("{:?}", setting.kind).to_lowercase(),
                        "value": value,
                        "secret": secret,
                    })
                })
                .collect();
            json!({
                "id": addon.id,
                "name": addon.name,
                "enabled": addon.enabled,
                "settings": settings,
            })
        })
        .collect();
    let catalog = ctx.catalog.as_ref().map(|catalog| {
        catalog
            .iter()
            .map(|entry| {
                json!({
                    "id": entry.id,
                    "name": entry.name,
                    "version": entry.version,
                    "native": entry.native,
                    "compatible": entry.compatible,
                })
            })
            .collect::<Vec<_>>()
    });
    json!({
        "installed": installed,
        "catalog": catalog,
        "catalog_note": catalog.is_none().then_some(
            "The extension catalog is not loaded yet. Open Settings → Extensions to load it."
        ),
    })
}

fn profiles(ctx: &SetupContext) -> Value {
    let accounts: Vec<Value> = ctx
        .profiles
        .profiles
        .iter()
        .map(|profile| {
            let active = ctx
                .profiles
                .active_profiles
                .get(&profile.provider)
                .is_some_and(|id| id == &profile.id);
            json!({
                "id": profile.id,
                "provider": profile.provider.as_str(),
                "label": profile.label,
                "active": active,
                "default": profile.is_default,
            })
        })
        .collect();
    json!({
        "default_provider": ctx.profiles.default_provider.as_str(),
        "accounts": accounts,
    })
}

fn tasks(ctx: &SetupContext) -> Result<Value, String> {
    let tasks: Vec<Value> = ctx
        .tasks()?
        .iter()
        .map(|task| {
            json!({
                "name": task.name,
                "command": task.command,
                "cwd": task.cwd,
                // Values can hold secrets: only the names.
                "env_names": task.env.keys().collect::<Vec<_>>(),
            })
        })
        .collect();
    Ok(Value::Array(tasks))
}

fn routines(ctx: &SetupContext) -> Result<Value, String> {
    let routines: Vec<Value> = ctx
        .routines()?
        .iter()
        .map(|routine| {
            json!({
                "id": routine.id,
                "name": routine.name,
                "prompt": routine.prompt,
                "summary": describe_routine(routine, ctx),
                "paused": routine.paused,
                "catch_up": routine.catch_up,
            })
        })
        .collect();
    Ok(Value::Array(routines))
}
