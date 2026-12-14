//! Shortcuts of extension commands: the commands enabled extensions contribute, their keys
//! (the manifest's default or the user's list), and which keys are bound.
//!
//! Extension keys come after the built-in shortcuts and never take a key from one: a key that a
//! built-in shortcut, a fixed binding, or an earlier extension already uses is skipped and
//! reported as a conflict in Settings → Keybindings.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::atomic::Ordering;

use creso_core::{KeyOverrides, KeymapPreset};
use gpui_kit::{Action, App, KeyBinding, Keystroke, NoAction, OperatingSystem};

use super::bindings::{search_toggle_bindings, styled_key_bindings};
use super::keymap::{BASE_BINDING_COUNT, is_shell_key, load_binding};
use super::style::{KeyStyle, resolve_binding};
use super::{BoundShortcutKey, SHORTCUT_SPECS, TERMINAL_CONTEXT, effective_keys_in};

/// Runs an extension command: from a context menu (with the clicked item for the Explorer and
/// tabs) or from its shortcut.
#[derive(Action, Clone, PartialEq, Eq)]
#[action(namespace = creso, no_json)]
pub(crate) struct RunExtensionCommand {
    pub(crate) addon: String,
    pub(crate) command: String,
    /// The Explorer item or tab the command was chosen for.
    pub(crate) target: Option<creso_extensions::editor_api::Target>,
    /// Whether the command came from its shortcut (its `when` conditions are checked then).
    pub(crate) from_shortcut: bool,
}

/// One command of an enabled extension, listed in Settings → Keybindings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ExtensionShortcut {
    /// Key of the command in `[keybindings]`: `extension:<addon>/<command>`.
    pub(crate) id: String,
    pub(crate) addon: String,
    pub(crate) command: String,
    /// Name of the extension (the section in the settings).
    pub(crate) extension: String,
    /// Label of the command.
    pub(crate) label: String,
    /// The manifest's shortcut, written with `secondary-` for the main modifier.
    pub(crate) default_key: Option<String>,
}

impl ExtensionShortcut {
    /// `[keybindings]` key of `command` of `addon`.
    pub(crate) fn id_for(addon: &str, command: &str) -> String {
        format!("extension:{addon}/{command}")
    }

    /// The keys in effect: the user's list when there is one, the manifest's default otherwise.
    pub(crate) fn effective_keys(&self, overrides: &KeyOverrides) -> Vec<String> {
        overrides.get(&self.id).map_or_else(
            || self.default_key.iter().cloned().collect(),
            |keys| {
                keys.iter()
                    .map(|key| key.trim())
                    .filter(|key| !key.is_empty())
                    .map(str::to_owned)
                    .collect()
            },
        )
    }

    /// The list to store after an edit: `None` (no entry) when it equals the default.
    pub(crate) fn override_for(&self, keys: Vec<String>) -> Option<Vec<String>> {
        let default: Vec<String> = self.default_key.iter().cloned().collect();
        (keys != default).then_some(keys)
    }

    /// "Text Tools: Count Words", as conflicts name the command.
    pub(crate) fn title(&self) -> String {
        format!("{}: {}", self.extension, self.label)
    }
}

/// A key of an extension command that was skipped because something else has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ExtensionConflict {
    /// The key as written in the manifest or `config.toml`.
    pub(crate) key: String,
    /// What has the key.
    pub(crate) with: String,
}

thread_local! {
    static SHORTCUTS: RefCell<Rc<[ExtensionShortcut]>> = RefCell::new(Rc::from([]));
    static CONFLICTS: RefCell<BTreeMap<String, Vec<ExtensionConflict>>> =
        const { RefCell::new(BTreeMap::new()) };
}

/// The commands of the enabled extensions, in inventory order.
pub(crate) fn current() -> Rc<[ExtensionShortcut]> {
    SHORTCUTS.with_borrow(Rc::clone)
}

/// Replaces the commands after the inventory changed. `true` when they differ, so the keys
/// have to be bound again.
pub(crate) fn set(shortcuts: Vec<ExtensionShortcut>) -> bool {
    SHORTCUTS.with_borrow_mut(|current| {
        if **current == *shortcuts {
            return false;
        }
        *current = Rc::from(shortcuts);
        true
    })
}

/// The skipped keys of the command with `id` as of the last binding.
pub(crate) fn conflicts_of(id: &str) -> Vec<ExtensionConflict> {
    CONFLICTS.with_borrow(|conflicts| conflicts.get(id).cloned().unwrap_or_default())
}

/// A resolved binding as keystrokes, so `cmd-s`, `secondary-s`, and `shift-cmd-s` spellings
/// compare equal. `None` for a key that does not parse.
pub(super) fn keystrokes(resolved: &str) -> Option<Vec<String>> {
    // No `secondary` is left after resolving, so the OS used for parsing does not matter.
    let os = OperatingSystem::Mac;
    resolved
        .split_whitespace()
        .map(|key| Keystroke::parse_with_os(key, os).map(|key| key.unparse(os)))
        .collect::<Result<Vec<_>, _>>()
        .ok()
        .filter(|keys| !keys.is_empty())
}

/// Whether two key sequences collide: equal, or one is the start of the other (a chord).
fn collide(first: &[String], second: &[String]) -> bool {
    let shorter = first.len().min(second.len());
    first.get(..shorter) == second.get(..shorter)
}

/// The keys to bind, as (index into the shortcuts, resolved key), and the skipped keys per id.
type Resolved = (
    Vec<(usize, String)>,
    BTreeMap<String, Vec<ExtensionConflict>>,
);

/// Keys that are taken, with what takes them.
pub(super) struct TakenKey {
    pub(super) keys: Vec<String>,
    pub(super) by: String,
}

/// The extension keys to bind, as (index into `shortcuts`, resolved key), and the skipped keys
/// per command id. A key is skipped when it collides with a `taken` key or with a key an
/// earlier extension command got.
pub(super) fn resolve(
    shortcuts: &[ExtensionShortcut],
    overrides: &KeyOverrides,
    style: KeyStyle,
    taken: &[TakenKey],
) -> Resolved {
    let mut bound: Vec<(usize, String, Vec<String>)> = Vec::new();
    let mut conflicts = BTreeMap::<String, Vec<ExtensionConflict>>::new();
    for (index, shortcut) in shortcuts.iter().enumerate() {
        for written in shortcut.effective_keys(overrides) {
            let resolved = resolve_binding(&written, style);
            let Some(keys) = keystrokes(&resolved) else {
                continue;
            };
            let blocker = taken
                .iter()
                .find(|taken| collide(&taken.keys, &keys))
                .map(|taken| taken.by.clone())
                .or_else(|| {
                    bound
                        .iter()
                        .find(|(_, _, other)| collide(other, &keys))
                        .and_then(|(other, _, _)| shortcuts.get(*other))
                        .filter(|other| other.id != shortcut.id)
                        .map(ExtensionShortcut::title)
                });
            match blocker {
                Some(with) => conflicts
                    .entry(shortcut.id.clone())
                    .or_default()
                    .push(ExtensionConflict { key: written, with }),
                None if bound
                    .iter()
                    .any(|(other, _, b)| *other == index && *b == keys) => {}
                None => bound.push((index, resolved, keys)),
            }
        }
    }
    (
        bound
            .into_iter()
            .map(|(index, resolved, _)| (index, resolved))
            .collect(),
        conflicts,
    )
}

/// Keys of the built-in shortcuts and fixed bindings under `style`.
fn taken_keys(
    overrides: &KeyOverrides,
    style: KeyStyle,
    preset: KeymapPreset,
    cx: &App,
) -> Vec<TakenKey> {
    const BUILT_IN: &str = "a built-in shortcut";
    let mut taken: Vec<TakenKey> = SHORTCUT_SPECS
        .iter()
        .flat_map(|spec| {
            effective_keys_in(spec, overrides, style)
                .into_iter()
                .filter_map(move |key| {
                    Some(TakenKey {
                        keys: keystrokes(&resolve_binding(&key, style))?,
                        by: spec.label.to_owned(),
                    })
                })
        })
        .collect();
    for binding in styled_key_bindings(style, preset)
        .into_iter()
        .chain(search_toggle_bindings(style))
    {
        if let Some(keys) = keystrokes(&resolve_binding(binding.key, style)) {
            taken.push(TakenKey {
                keys,
                by: BUILT_IN.to_owned(),
            });
        }
    }
    // The UI components' and the plain bindings, as bound at the start.
    let keymap = cx.key_bindings();
    let keymap = keymap.borrow();
    let os = OperatingSystem::Mac;
    for binding in keymap
        .bindings()
        .take(BASE_BINDING_COUNT.load(Ordering::Relaxed))
    {
        let keys: Vec<String> = binding
            .keystrokes()
            .iter()
            .map(|key| key.inner().unparse(os))
            .collect();
        if !keys.is_empty() && !binding.action().as_any().is::<NoAction>() {
            taken.push(TakenKey {
                keys,
                by: BUILT_IN.to_owned(),
            });
        }
    }
    taken
}

/// Bindings of the extension commands under `style`, and the keys they bind (so the next
/// rebinding can disable them). Also remembers the skipped keys for the settings.
pub(super) fn bindings(
    overrides: &KeyOverrides,
    style: KeyStyle,
    preset: KeymapPreset,
    cx: &App,
) -> (Vec<KeyBinding>, Vec<BoundShortcutKey>) {
    let shortcuts = current();
    if shortcuts.is_empty() {
        CONFLICTS.with_borrow_mut(BTreeMap::clear);
        return (Vec::new(), Vec::new());
    }
    let taken = taken_keys(overrides, style, preset, cx);
    let (bound, conflicts) = resolve(&shortcuts, overrides, style, &taken);
    CONFLICTS.with_borrow_mut(|current| *current = conflicts);
    let mut bindings = Vec::new();
    let mut newly_bound = Vec::new();
    let mut passthrough = Vec::new();
    for (index, key) in bound {
        let Some(shortcut) = shortcuts.get(index) else {
            continue;
        };
        let action = RunExtensionCommand {
            addon: shortcut.addon.clone(),
            command: shortcut.command.clone(),
            target: None,
            from_shortcut: true,
        };
        if let Some(binding) = load_binding(&key, Box::new(action), None, cx) {
            bindings.push(binding);
            if is_shell_key(&key, style) {
                passthrough.extend(load_binding(
                    &key,
                    Box::new(NoAction),
                    Some(TERMINAL_CONTEXT),
                    cx,
                ));
            }
            newly_bound.push((key, None));
        }
    }
    bindings.extend(passthrough);
    (bindings, newly_bound)
}

#[cfg(test)]
mod tests;
