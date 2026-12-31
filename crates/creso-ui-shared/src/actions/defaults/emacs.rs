//! Default keys of the Emacs keymap preset. Each entry is the full key list of the action under
//! the preset (the Default keys it keeps plus the Emacs ones), so user overrides still replace
//! the whole list like they do for the Default preset.
//!
//! `M-` is Alt (Option on macOS). Under the macOS layout the Emacs keys
//! only add Ctrl/Alt keys that nothing else uses. With the Linux Ctrl shortcuts the actions whose
//! keys Emacs takes move to Emacs's own keys for them (`C-s` Find, `C-x k` Close Tab, …).

use super::KeyStyle;

/// The action's keys under the Emacs preset and `style`, or `None` when the preset keeps the
/// Default keys.
pub(super) fn emacs_defaults(id: &str, style: KeyStyle) -> Option<&'static [&'static str]> {
    match style {
        KeyStyle::Mac => mac_layout(id),
        KeyStyle::LinuxCtrl => linux_ctrl(id),
    }
}

fn mac_layout(id: &str) -> Option<&'static [&'static str]> {
    Some(match id {
        "move_left" => &["left", "ctrl-b"],
        "move_right" => &["right", "ctrl-f"],
        "move_up" => &["up", "ctrl-p"],
        "move_down" => &["down", "ctrl-n"],
        "move_word_left" => &["alt-left", "alt-b"],
        "move_word_right" => &["alt-right", "alt-f"],
        // macOS text fields already move to the line start and end with Ctrl+A / Ctrl+E.
        "move_buffer_start" => &["secondary-up", "alt-<"],
        "move_buffer_end" => &["secondary-down", "alt->"],
        "page_up" => &["pageup", "alt-v"],
        "page_down" => &["pagedown", "ctrl-v"],
        "delete_to_end_of_line" => &["secondary-delete", "ctrl-k"],
        "save_file" => &["secondary-s", "ctrl-x ctrl-s"],
        "focus_other_pane" => &["ctrl-x o"],
        "command_search" => &["alt-x"],
        _ => return None,
    })
}

/// The Linux Ctrl shortcuts: Emacs keys plus the actions they push off their Ctrl keys.
fn linux_ctrl(id: &str) -> Option<&'static [&'static str]> {
    Some(match id {
        "move_left" => &["left", "ctrl-b"],
        "move_right" => &["right", "ctrl-f"],
        "move_up" => &["up", "ctrl-p"],
        "move_down" => &["down", "ctrl-n"],
        "move_word_left" => &["ctrl-left", "alt-b"],
        "move_word_right" => &["ctrl-right", "alt-f"],
        "move_line_start" => &["home", "ctrl-a"],
        "move_line_end" => &["end", "ctrl-e"],
        "move_buffer_start" => &["ctrl-home", "alt-<"],
        "move_buffer_end" => &["ctrl-end", "alt->"],
        "page_up" => &["pageup", "alt-v"],
        "page_down" => &["pagedown", "ctrl-v"],
        "delete_to_end_of_line" => &["ctrl-k"],
        "focus_other_pane" => &["ctrl-x o"],
        "command_search" => &["alt-x"],
        // Moved off Ctrl keys that Emacs uses, to Emacs's keys for the same thing where it has
        // one (`C-s` search, `C-x k` kill buffer, `C-x b` switch buffer, `C-x d` dired).
        "save_file" => &["ctrl-x ctrl-s"],
        "find_in_file" => &["ctrl-s"],
        "quick_open" => &["ctrl-t", "ctrl-x b"],
        "close_tab" => &["ctrl-x k"],
        "toggle_sidebar" => &["ctrl-x d"],
        "new_tab" => &["ctrl-x ctrl-n"],
        // `C-k` deletes to the end of the line, so it cannot start the fold chords.
        "fold_all" => &["ctrl-x ctrl-0"],
        "unfold_all" => &["ctrl-x ctrl-j"],
        _ => return None,
    })
}

#[cfg(test)]
mod tests;
