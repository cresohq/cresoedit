//! Shortcuts that share a key: every key of every action is compared with every key of the
//! others.

use std::collections::BTreeMap;

use creso_core::KeyOverrides;
use creso_kit::{Keystroke, OperatingSystem, SharedString};

use crate::actions::{KeyStyle, SHORTCUT_SPECS, effective_keys_in, resolve_binding};

/// One key of one action.
pub(super) struct ShortcutAssignment {
    pub(super) id: &'static str,
    pub(super) label: &'static str,
    pub(super) contexts: &'static [Option<&'static str>],
    /// The key as written in the catalog or `config.toml`, for display.
    pub(super) written: String,
    /// The parsed keystrokes the key stands for.
    pub(super) keys: Vec<String>,
}

/// A key of an action that another action has too.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct KeyConflict {
    /// The key as written in the catalog or `config.toml`.
    pub(super) key: String,
    /// Label of the other action.
    pub(super) with: SharedString,
}

/// Shortcuts that share a key on purpose: inside its own contexts the first one takes the key
/// over from the second. Find in Terminal is the terminal's Find in File (`⌘F`) and, with the
/// Linux Ctrl shortcuts, takes `Ctrl+Shift+F` from Find in Project there as Linux terminals do.
const INTENDED_OVERRIDES: &[(&str, &str)] = &[
    ("find_in_terminal", "find_in_file"),
    ("find_in_terminal", "focus_project_search"),
];

fn is_intended_override(first: &str, second: &str) -> bool {
    INTENDED_OVERRIDES
        .iter()
        .any(|pair| *pair == (first, second) || *pair == (second, first))
}

/// Reports identical keys of different actions whose contexts can receive the same shortcut.
pub(super) fn shortcut_conflicts(
    assignments: &[ShortcutAssignment],
) -> BTreeMap<&'static str, Vec<KeyConflict>> {
    let mut conflicts = BTreeMap::<_, Vec<_>>::new();
    for (index, first) in assignments.iter().enumerate() {
        if first.keys.is_empty() {
            continue;
        }
        for second in assignments.iter().skip(index + 1) {
            if first.id != second.id
                && first.keys == second.keys
                && !is_intended_override(first.id, second.id)
                && first.contexts.iter().any(|first| {
                    second
                        .contexts
                        .iter()
                        .any(|second| first.is_none() || second.is_none() || first == second)
                })
            {
                conflicts.entry(first.id).or_default().push(KeyConflict {
                    key: first.written.clone(),
                    with: second.label.into(),
                });
                conflicts.entry(second.id).or_default().push(KeyConflict {
                    key: second.written.clone(),
                    with: first.label.into(),
                });
            }
        }
    }
    conflicts
}

/// Keys that several shortcuts share under `style`, compared after resolving the main modifier
/// and parsing, so `cmd-s`, `secondary-s`, and `shift-secondary-s` spellings agree.
pub(super) fn effective_shortcut_conflicts(
    overrides: &KeyOverrides,
    style: KeyStyle,
) -> BTreeMap<&'static str, Vec<KeyConflict>> {
    // No `secondary` is left after resolving, so the OS used for parsing does not matter.
    let os = OperatingSystem::Mac;
    let assignments: Vec<_> = SHORTCUT_SPECS
        .iter()
        .flat_map(|spec| {
            effective_keys_in(spec, overrides, style)
                .into_iter()
                .filter_map(move |written| {
                    let keys = resolve_binding(&written, style)
                        .split_whitespace()
                        .map(|key| Keystroke::parse_with_os(key, os).map(|key| key.unparse(os)))
                        .collect::<Result<Vec<_>, _>>()
                        .ok()?;
                    Some(ShortcutAssignment {
                        id: spec.id,
                        label: spec.label.text(),
                        contexts: spec.contexts,
                        written,
                        keys,
                    })
                })
        })
        .collect();
    shortcut_conflicts(&assignments)
}

#[cfg(test)]
mod tests;
