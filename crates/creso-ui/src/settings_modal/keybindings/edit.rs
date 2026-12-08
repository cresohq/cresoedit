//! Changes to the keys of the shortcuts from Settings → Shortcuts.
//!
//! Free functions over [`CresoWorkspace`] so the coordinator does not grow another `impl` file.

use gpui_kit::{Context, Window};

use super::recording::{KeySlot, ShortcutRecording};
use crate::actions::{
    KeyEdit, KeyStyle, SHORTCUT_SPECS, edited_keys, effective_keys_in, format_shortcut_display,
    override_for,
};
use crate::modals::ActiveModal;
use crate::workspace::CresoWorkspace;

/// Records the next key press into `slot` of the action `action_id`.
pub(super) fn begin_recording(
    ws: &mut CresoWorkspace,
    action_id: &'static str,
    slot: KeySlot,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    if let Some(ActiveModal::Settings(state)) = &mut ws.modal.active {
        state.recording_shortcut = Some(ShortcutRecording { action_id, slot });
        state.focus_handle.focus(window, cx);
        cx.notify();
    }
}

pub(super) fn stop_recording(ws: &mut CresoWorkspace, cx: &mut Context<'_, CresoWorkspace>) {
    if let Some(ActiveModal::Settings(state)) = &mut ws.modal.active {
        state.recording_shortcut = None;
    }
    cx.notify();
}

/// Changes one key of `action_id`, stores the result (no entry when it equals the defaults),
/// and binds it.
pub(super) fn edit_keys(
    ws: &mut CresoWorkspace,
    action_id: &'static str,
    edit: KeyEdit,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let Some(spec) = SHORTCUT_SPECS.iter().find(|spec| spec.id == action_id) else {
        return;
    };
    let style = KeyStyle::current();
    let current = effective_keys_in(spec, &ws.config.keybindings, style);
    // A recording slot points into the list as it was, so any change ends the recording.
    stop_recording(ws, cx);
    let message = match &edit {
        KeyEdit::Add(key) | KeyEdit::Replace(_, key) => {
            format!("Shortcut updated: {}", format_shortcut_display(key))
        }
        KeyEdit::Remove(index) => current.get(*index).map_or_else(
            || String::from("Shortcut removed"),
            |key| format!("Shortcut removed: {}", format_shortcut_display(key)),
        ),
    };
    let edited = edited_keys(&current, edit, style);
    if edited == current {
        return;
    }
    match override_for(spec, edited, style) {
        Some(keys) => {
            ws.config.keybindings.insert(action_id.to_owned(), keys);
        }
        None => {
            ws.config.keybindings.remove(action_id);
        }
    }
    ws.reapply_keybindings(cx);
    ws.persist_config_async(cx);
    ws.set_info(message);
    cx.notify();
}

/// Gives `action_id` its full list of default keys again.
pub(super) fn reset_keys(
    ws: &mut CresoWorkspace,
    action_id: &'static str,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    stop_recording(ws, cx);
    if ws.config.keybindings.remove(action_id).is_some() {
        ws.reapply_keybindings(cx);
        ws.persist_config_async(cx);
        ws.set_info("Shortcut reset to default");
        cx.notify();
    }
}

pub(super) fn reset_all(ws: &mut CresoWorkspace, cx: &mut Context<'_, CresoWorkspace>) {
    stop_recording(ws, cx);
    if !ws.config.keybindings.is_empty() {
        ws.config.keybindings.clear();
        ws.reapply_keybindings(cx);
        ws.persist_config_async(cx);
        ws.set_info("All shortcuts reset to defaults");
        cx.notify();
    }
}
