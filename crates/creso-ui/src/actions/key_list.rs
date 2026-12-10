//! The keys of one customizable action: its defaults or the user's own list, and the edits
//! Settings → Shortcuts makes to that list.

use creso_core::{KeyOverrides, KeymapPreset};

use super::defaults::default_keys_in;
use super::style::{KeyStyle, same_binding};
use super::{ShortcutSpec, default_keys, preset};

/// The keys of `spec` in effect under `style`, as written in the catalog or `config.toml`:
/// the user's list when there is one, the defaults of the style and preset otherwise.
pub(crate) fn effective_keys_in(
    spec: &ShortcutSpec,
    overrides: &KeyOverrides,
    style: KeyStyle,
) -> Vec<String> {
    effective_keys_with(spec, overrides, style, preset::current())
}

/// [`effective_keys_in`] for an explicit keymap preset. The user's list wins under every
/// preset, so switching presets keeps it.
pub(crate) fn effective_keys_with(
    spec: &ShortcutSpec,
    overrides: &KeyOverrides,
    style: KeyStyle,
    keymap_preset: KeymapPreset,
) -> Vec<String> {
    overrides.get(spec.id).map_or_else(
        || {
            default_keys_in(spec, style, keymap_preset)
                .iter()
                .map(|key| (*key).to_owned())
                .collect()
        },
        |keys| {
            keys.iter()
                .map(|key| key.trim())
                .filter(|key| !key.is_empty())
                .map(str::to_owned)
                .collect()
        },
    )
}

/// [`effective_keys_in`] for the style in effect.
pub(crate) fn effective_keys(spec: &ShortcutSpec, overrides: &KeyOverrides) -> Vec<String> {
    effective_keys_in(spec, overrides, KeyStyle::current())
}

/// The key shown for `spec` in menus, tooltips, and labels: its first key, `""` when unbound.
pub(crate) fn primary_key(spec: &ShortcutSpec, overrides: &KeyOverrides) -> String {
    effective_keys(spec, overrides)
        .into_iter()
        .next()
        .unwrap_or_default()
}

/// One change to the keys of an action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum KeyEdit {
    /// Puts a new key in place of the key at this index.
    Replace(usize, String),
    /// Adds a key at the end.
    Add(String),
    /// Removes the key at this index.
    Remove(usize),
}

/// `keys` after `edit`. A key that is already in the list is not added a second time.
pub(crate) fn edited_keys(keys: &[String], edit: KeyEdit, style: KeyStyle) -> Vec<String> {
    let mut out = keys.to_vec();
    match edit {
        KeyEdit::Remove(index) => {
            if index < out.len() {
                out.remove(index);
            }
        }
        KeyEdit::Add(key) => {
            if !out.iter().any(|kept| same_binding(kept, &key, style)) {
                out.push(key);
            }
        }
        KeyEdit::Replace(index, key) => {
            let Some(slot) = out.get_mut(index) else {
                return out;
            };
            slot.clone_from(&key);
            let mut position = 0;
            out.retain(|kept| {
                let keep = position == index || !same_binding(kept, &key, style);
                position += 1;
                keep
            });
        }
    }
    out
}

/// What to store for an action whose keys are now `keys`: `None` when they are its defaults
/// under `style` (in the same order), so the action follows the defaults again.
pub(crate) fn override_for(
    spec: &ShortcutSpec,
    keys: Vec<String>,
    style: KeyStyle,
) -> Option<Vec<String>> {
    let defaults = default_keys(spec, style);
    let is_default = keys.len() == defaults.len()
        && keys
            .iter()
            .zip(defaults)
            .all(|(key, default)| same_binding(key, default, style));
    (!is_default).then_some(keys)
}

#[cfg(test)]
mod tests;
