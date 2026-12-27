//! Searching Settings → Shortcuts, also by pressing a key: which shortcuts match, and which key
//! presses stay with the search field instead of becoming a shortcut search.

use crate::actions::{KeyStyle, ShortcutSpec, format_binding, resolve_binding, same_binding};
use crate::settings_modal::settings_query_matches;

/// Whether the row of `spec` (shown under `category`) matches the lowercase `query`: by its
/// label, its category, or one of its `keys`.
pub(super) fn shortcut_matches(
    spec: &ShortcutSpec,
    category: &str,
    keys: &[String],
    style: KeyStyle,
    query: &str,
) -> bool {
    entry_matches(
        &[
            spec.label.text(),
            spec.label.english(),
            spec.category.text(),
            category,
            "shortcut",
            "shortcuts",
        ],
        keys,
        style,
        query,
    )
}

/// Whether a row with these `labels` and `keys` matches the lowercase `query`.
pub(super) fn entry_matches(
    labels: &[&str],
    keys: &[String],
    style: KeyStyle,
    query: &str,
) -> bool {
    settings_query_matches(query, labels) || keys.iter().any(|key| key_matches(key, style, query))
}

/// Whether `key` matches `query`. A query with a `-` is a keystroke, pressed or typed: it must
/// be one of the key's keystrokes in any spelling, or the start of one as written or resolved
/// (`ctrl-shift` finds Ctrl+Shift+Tab). So Ctrl+P does not find Ctrl+Shift+P or Ctrl+PageDown.
/// Other text is looked for anywhere in the key as written, resolved for `style`, and shown.
fn key_matches(key: &str, style: KeyStyle, query: &str) -> bool {
    let resolved = resolve_binding(key, style);
    if query.contains('-') {
        return same_binding(key, query, style)
            || key
                .split_whitespace()
                .any(|keystroke| same_binding(keystroke, query, style))
            || [key, resolved.as_str()]
                .iter()
                .any(|written| starts_a_keystroke(&written.to_lowercase(), query));
    }
    let shown = format_binding(key, style).to_lowercase();
    settings_query_matches(query, &[key, &resolved, &shown])
}

/// Whether `query` starts one of the keystrokes of `key` and ends at a modifier boundary.
fn starts_a_keystroke(key: &str, query: &str) -> bool {
    key.split(' ').any(|keystroke| {
        keystroke
            .strip_prefix(query)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
    })
}

/// Whether a captured binding (see [`crate::actions::keystroke_to_binding_string`]) is one of
/// the usual clipboard, undo, and caret commands of a text field. Those keep working in the
/// search field; every other shortcut pressed there searches for itself.
pub(super) fn is_text_field_command(binding: &str, style: KeyStyle) -> bool {
    matches!(
        binding,
        "cmd-a"
            | "cmd-c"
            | "cmd-v"
            | "cmd-x"
            | "cmd-z"
            | "cmd-shift-z"
            | "cmd-left"
            | "cmd-right"
            | "cmd-shift-left"
            | "cmd-shift-right"
            | "ctrl-a"
            | "ctrl-c"
            | "ctrl-v"
            | "ctrl-x"
            | "ctrl-z"
            | "ctrl-y"
            | "alt-left"
            | "alt-right"
            | "alt-shift-left"
            | "alt-shift-right"
    ) || (style != KeyStyle::Mac
        && matches!(
            binding,
            // Word movement, word deletion, and redo of Linux text fields.
            "ctrl-left"
                | "ctrl-right"
                | "ctrl-shift-left"
                | "ctrl-shift-right"
                | "ctrl-backspace"
                | "ctrl-delete"
                | "ctrl-shift-z"
        ))
}

#[cfg(test)]
mod tests;
