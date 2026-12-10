//! Default keys per style and keymap preset. Most shortcuts only swap the main modifier (see
//! [`super::style::resolve_binding`]); the ones listed here get different keys on Linux, and
//! the Emacs preset replaces the defaults of some actions (see [`emacs`]).

mod emacs;

use creso_core::KeymapPreset;

use super::style::KeyStyle;
use super::{CURSOR_MOVEMENT, ShortcutSpec, preset};

/// Default keys of `spec` under `style` and the preset in effect, as written in the catalog
/// (`secondary-…`). The first one is shown in menus and tooltips.
pub(crate) fn default_keys(spec: &ShortcutSpec, style: KeyStyle) -> &'static [&'static str] {
    default_keys_in(spec, style, preset::current())
}

/// [`default_keys`] for an explicit preset.
pub(crate) fn default_keys_in(
    spec: &ShortcutSpec,
    style: KeyStyle,
    preset: KeymapPreset,
) -> &'static [&'static str] {
    if preset == KeymapPreset::Emacs
        && let Some(keys) = emacs::emacs_defaults(spec.id, style)
    {
        return keys;
    }
    base_default_keys(spec, style)
}

/// Default keys of the Default preset.
fn base_default_keys(spec: &ShortcutSpec, style: KeyStyle) -> &'static [&'static str] {
    if style != KeyStyle::Mac
        && let Some(keys) = linux_motion_defaults(spec.id, style)
    {
        return keys;
    }
    if style == KeyStyle::LinuxCtrl
        && let Some(keys) = linux_ctrl_defaults(spec.id)
    {
        return keys;
    }
    spec.default_keys
}

/// Keys of `spec` that the input component (or the fixed macOS-layout bindings) already bind:
/// the Default-preset keys of a cursor movement action. They are not bound a second time, so
/// they keep the precedence they have today (the Quick Open list still owns ↑ and ↓).
pub(crate) fn prebound_keys(spec: &ShortcutSpec, style: KeyStyle) -> &'static [&'static str] {
    if spec.category == CURSOR_MOVEMENT {
        base_default_keys(spec, style)
    } else {
        &[]
    }
}

/// Cursor movement keys on Linux: the input component binds the Linux keys (Ctrl+arrows,
/// Ctrl+Home/End), and the macOS layout on Super adds the macOS ones next to them.
fn linux_motion_defaults(id: &str, style: KeyStyle) -> Option<&'static [&'static str]> {
    let ctrl = style == KeyStyle::LinuxCtrl;
    Some(match id {
        "move_word_left" if ctrl => &["ctrl-left"],
        "move_word_left" => &["alt-left", "ctrl-left"],
        "move_word_right" if ctrl => &["ctrl-right"],
        "move_word_right" => &["alt-right", "ctrl-right"],
        "move_line_start" if ctrl => &["home"],
        "move_line_start" => &["secondary-left", "home"],
        "move_line_end" if ctrl => &["end"],
        "move_line_end" => &["secondary-right", "end"],
        "move_buffer_start" if ctrl => &["ctrl-home"],
        "move_buffer_start" => &["secondary-up", "ctrl-home"],
        "move_buffer_end" if ctrl => &["ctrl-end"],
        "move_buffer_end" => &["secondary-down", "ctrl-end"],
        "delete_to_end_of_line" if ctrl => &[],
        _ => return None,
    })
}

/// Defaults under [`KeyStyle::LinuxCtrl`] where swapping Cmd for Ctrl does not work.
fn linux_ctrl_defaults(id: &str) -> Option<&'static [&'static str]> {
    Some(match id {
        // `cmd-ctrl-g` would need Ctrl twice.
        "select_all_occurrences" => &["ctrl-f2"],
        // Ctrl+Alt+Up/Down switch workspaces on GNOME.
        "add_cursor_above" => &["ctrl-shift-up"],
        "add_cursor_below" => &["ctrl-shift-down"],
        // Ctrl+Y is Redo in Linux editors.
        "toggle_terminal" => &["ctrl-j"],
        // Browser-style tab cycling instead of Ctrl+Alt+arrows (GNOME workspaces).
        "next_tab" => &["ctrl-tab", "ctrl-pagedown"],
        "prev_tab" => &["ctrl-shift-tab", "ctrl-pageup"],
        // Ctrl+- is Zoom Out here; Alt+arrows are the history keys of Linux browsers and editors.
        "go_back" => &["alt-left"],
        "go_forward" => &["alt-right"],
        // Ctrl+F belongs to the shell; Ctrl+Shift+F is Find in Linux terminals.
        "find_in_terminal" => &["ctrl-shift-f"],
        _ => return None,
    })
}

#[cfg(test)]
mod tests;
