//! Default keys per style. Most shortcuts only swap the main modifier (see
//! [`super::style::resolve_binding`]); the ones listed here get different keys on Linux.

use super::ShortcutSpec;
use super::style::KeyStyle;

/// Default keys of `spec` under `style`, as written in the catalog (`secondary-…`). The first
/// one is shown in menus and tooltips.
pub(crate) fn default_keys(spec: &ShortcutSpec, style: KeyStyle) -> &'static [&'static str] {
    if style == KeyStyle::LinuxCtrl
        && let Some(keys) = linux_ctrl_defaults(spec.id)
    {
        return keys;
    }
    spec.default_keys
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
