//! Keeps `agents.json` entries of providers this build does not know.
//!
//! Older builds read files written by newer ones (and the other way around). Entries of unknown
//! providers are moved aside before parsing and written back unchanged on save, so opening an
//! older build never drops account profiles or other settings of newer providers.

use serde_json::{Map, Value};

use crate::ProviderId;

/// Top-level maps keyed by provider id.
const PROVIDER_MAPS: [&str; 4] = [
    "custom_binaries",
    "active_profiles",
    "preferred_models",
    "preferred_config",
];
/// Maps keyed by provider id inside each `workspace_prefs` entry.
const WORKSPACE_PROVIDER_MAPS: [&str; 2] = ["preferred_models", "preferred_config"];
const PROFILES: &str = "profiles";
const DISABLED: &str = "disabled_providers";
const DEFAULT_PROVIDER: &str = "default_provider";
const WORKSPACE_PREFS: &str = "workspace_prefs";

fn is_foreign(key: &str) -> bool {
    ProviderId::from_stored_key(key).is_none()
}

fn is_foreign_value(value: &Value) -> bool {
    value.as_str().is_some_and(is_foreign)
}

fn is_foreign_profile(profile: &Value) -> bool {
    profile.get("provider").is_some_and(is_foreign_value)
}

/// Removes entries of unknown providers from `root` and returns them as an overlay with the same
/// layout as the file (`Value::Null` when there are none).
pub(super) fn split(root: &mut Value) -> Value {
    let Some(root) = root.as_object_mut() else {
        return Value::Null;
    };
    let mut overlay = Map::new();
    for key in PROVIDER_MAPS {
        if let Some(foreign) = take_foreign_keys(root.get_mut(key)) {
            overlay.insert(key.to_owned(), Value::Object(foreign));
        }
    }
    for (key, is_foreign_item) in [
        (PROFILES, is_foreign_profile as fn(&Value) -> bool),
        (DISABLED, is_foreign_value),
    ] {
        if let Some(Value::Array(items)) = root.get_mut(key) {
            let (foreign, known): (Vec<_>, Vec<_>) =
                std::mem::take(items).into_iter().partition(is_foreign_item);
            *items = known;
            if !foreign.is_empty() {
                overlay.insert(key.to_owned(), Value::Array(foreign));
            }
        }
    }
    if root.get(DEFAULT_PROVIDER).is_some_and(is_foreign_value)
        && let Some(default) = root.remove(DEFAULT_PROVIDER)
    {
        overlay.insert(DEFAULT_PROVIDER.to_owned(), default);
    }
    if let Some(Value::Object(workspaces)) = root.get_mut(WORKSPACE_PREFS) {
        let mut foreign_workspaces = Map::new();
        for (workspace, prefs) in workspaces.iter_mut() {
            let Some(prefs) = prefs.as_object_mut() else {
                continue;
            };
            let mut foreign_prefs = Map::new();
            for key in WORKSPACE_PROVIDER_MAPS {
                if let Some(foreign) = take_foreign_keys(prefs.get_mut(key)) {
                    foreign_prefs.insert(key.to_owned(), Value::Object(foreign));
                }
            }
            if !foreign_prefs.is_empty() {
                foreign_workspaces.insert(workspace.clone(), Value::Object(foreign_prefs));
            }
        }
        if !foreign_workspaces.is_empty() {
            overlay.insert(
                WORKSPACE_PREFS.to_owned(),
                Value::Object(foreign_workspaces),
            );
        }
    }
    if overlay.is_empty() {
        Value::Null
    } else {
        Value::Object(overlay)
    }
}

/// Writes the entries kept by [`split`] back into a serialized config.
///
/// `default_replaced` tells whether the in-memory default provider still is the value used in
/// place of the unknown one; a default chosen in this build wins.
pub(super) fn merge(root: &mut Value, overlay: &Value, default_replaced: bool) {
    let (Some(root), Some(overlay)) = (root.as_object_mut(), overlay.as_object()) else {
        return;
    };
    for key in PROVIDER_MAPS {
        merge_keys(root, key, overlay.get(key));
    }
    if let Some(Value::Array(foreign)) = overlay.get(PROFILES)
        && let Some(items) = array_entry(root, PROFILES)
    {
        for profile in foreign {
            let id = profile.get("id");
            if id.is_none() || !items.iter().any(|item| item.get("id") == id) {
                items.push(profile.clone());
            }
        }
    }
    if let Some(Value::Array(foreign)) = overlay.get(DISABLED)
        && let Some(items) = array_entry(root, DISABLED)
    {
        for provider in foreign {
            if !items.contains(provider) {
                items.push(provider.clone());
            }
        }
    }
    if default_replaced && let Some(default) = overlay.get(DEFAULT_PROVIDER) {
        root.insert(DEFAULT_PROVIDER.to_owned(), default.clone());
    }
    if let Some(Value::Object(workspaces)) = overlay.get(WORKSPACE_PREFS) {
        let Some(target) = object_entry(root, WORKSPACE_PREFS) else {
            return;
        };
        for (workspace, prefs) in workspaces {
            let Some(target) = object_entry(target, workspace) else {
                continue;
            };
            for key in WORKSPACE_PROVIDER_MAPS {
                merge_keys(target, key, prefs.get(key));
            }
        }
    }
}

/// Drops the kept default provider, because the user picked one this build knows.
pub(super) fn forget_default(overlay: &mut Value) {
    if let Some(entries) = overlay.as_object_mut() {
        entries.remove(DEFAULT_PROVIDER);
        if entries.is_empty() {
            *overlay = Value::Null;
        }
    }
}

fn take_foreign_keys(map: Option<&mut Value>) -> Option<Map<String, Value>> {
    let map = map?.as_object_mut()?;
    let keys: Vec<String> = map.keys().filter(|key| is_foreign(key)).cloned().collect();
    if keys.is_empty() {
        return None;
    }
    let mut foreign = Map::new();
    for key in keys {
        if let Some(value) = map.remove(&key) {
            foreign.insert(key, value);
        }
    }
    Some(foreign)
}

fn merge_keys(root: &mut Map<String, Value>, key: &str, foreign: Option<&Value>) {
    let Some(Value::Object(foreign)) = foreign else {
        return;
    };
    let Some(target) = object_entry(root, key) else {
        return;
    };
    for (provider, value) in foreign {
        target
            .entry(provider.clone())
            .or_insert_with(|| value.clone());
    }
}

/// Returns the object stored under `key`, creating it when it is missing or `null`.
fn object_entry<'a>(
    root: &'a mut Map<String, Value>,
    key: &str,
) -> Option<&'a mut Map<String, Value>> {
    let entry = root
        .entry(key.to_owned())
        .or_insert_with(|| Value::Object(Map::new()));
    if entry.is_null() {
        *entry = Value::Object(Map::new());
    }
    entry.as_object_mut()
}

fn array_entry<'a>(root: &'a mut Map<String, Value>, key: &str) -> Option<&'a mut Vec<Value>> {
    let entry = root
        .entry(key.to_owned())
        .or_insert_with(|| Value::Array(Vec::new()));
    if !entry.is_array() {
        *entry = Value::Array(Vec::new());
    }
    entry.as_array_mut()
}
