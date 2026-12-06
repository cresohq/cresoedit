//! Default keys per style. Most shortcuts only swap the main modifier (see
//! [`super::style::resolve_binding`]); the ones listed here get a different key on Linux.

use super::ShortcutSpec;
use super::style::KeyStyle;

/// Default key of `spec` under `style`, as written in the catalog (`secondary-…`).
pub(crate) fn default_key(spec: &ShortcutSpec, style: KeyStyle) -> &'static str {
    if style == KeyStyle::LinuxCtrl
        && let Some(key) = linux_ctrl_default(spec.id)
    {
        return key;
    }
    spec.default_key
}

/// Defaults under [`KeyStyle::LinuxCtrl`] where swapping Cmd for Ctrl does not work.
fn linux_ctrl_default(id: &str) -> Option<&'static str> {
    Some(match id {
        // `cmd-ctrl-g` would need Ctrl twice.
        "select_all_occurrences" => "ctrl-f2",
        // Ctrl+Alt+Up/Down switch workspaces on GNOME.
        "add_cursor_above" => "ctrl-shift-up",
        "add_cursor_below" => "ctrl-shift-down",
        // Ctrl+Y is Redo in Linux editors.
        "toggle_terminal" => "ctrl-j",
        _ => return None,
    })
}
