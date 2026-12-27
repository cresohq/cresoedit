//! Changes to the keys of the shortcuts from Settings → Shortcuts.
//!
//! Free functions over [`CresoWorkspace`] so the coordinator does not grow another `impl` file.

use gpui_kit::{Context, Window};

use super::recording::{KeySlot, ShortcutId, ShortcutRecording};
use crate::actions::{
    KeyEdit, KeyStyle, SHORTCUT_SPECS, edited_keys, effective_keys_in, extension_keys,
    format_shortcut_display, override_for,
};
use crate::modals::ActiveModal;
use crate::workspace::CresoWorkspace;

/// Records the next key press into `slot` of the row `action_id`.
pub(super) fn begin_recording(
    ws: &mut CresoWorkspace,
    action_id: ShortcutId,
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

/// The keys of a row in effect, and the list to store after an edit (`None` when it equals
/// the defaults). `None` for a row that no longer exists.
type KeyRow = (Vec<String>, Box<dyn Fn(Vec<String>) -> Option<Vec<String>>>);

fn key_row(ws: &CresoWorkspace, action_id: &ShortcutId, style: KeyStyle) -> Option<KeyRow> {
    match action_id {
        ShortcutId::BuiltIn(id) => {
            let spec = SHORTCUT_SPECS.iter().find(|spec| spec.id == *id)?;
            let current = effective_keys_in(spec, &ws.config.keybindings, style);
            Some((
                current,
                Box::new(move |keys| override_for(spec, keys, style)),
            ))
        }
        ShortcutId::Extension(id) => {
            let shortcut = extension_keys::current()
                .iter()
                .find(|shortcut| shortcut.id == *id)?
                .clone();
            let current = shortcut.effective_keys(&ws.config.keybindings);
            Some((current, Box::new(move |keys| shortcut.override_for(keys))))
        }
    }
}

/// Changes one key of `action_id`, stores the result (no entry when it equals the defaults),
/// and binds it.
pub(super) fn edit_keys(
    ws: &mut CresoWorkspace,
    action_id: &ShortcutId,
    edit: KeyEdit,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let style = KeyStyle::current();
    let Some((current, stored)) = key_row(ws, action_id, style) else {
        return;
    };
    // A recording slot points into the list as it was, so any change ends the recording.
    stop_recording(ws, cx);
    let message = match &edit {
        KeyEdit::Add(key) | KeyEdit::Replace(_, key) => {
            tr!(
                "settings.edit.shortcut_updated",
                shortcut_display = format_shortcut_display(key)
            )
        }
        KeyEdit::Remove(index) => current.get(*index).map_or_else(
            || String::from(tr!("settings.edit.shortcut_removed_2")),
            |key| {
                tr!(
                    "settings.edit.shortcut_removed",
                    shortcut_display = format_shortcut_display(key)
                )
            },
        ),
    };
    let edited = edited_keys(&current, edit, style);
    if edited == current {
        return;
    }
    match stored(edited) {
        Some(keys) => {
            ws.config
                .keybindings
                .insert(action_id.key().to_owned(), keys);
        }
        None => {
            ws.config.keybindings.remove(action_id.key());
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
    action_id: &ShortcutId,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    stop_recording(ws, cx);
    if ws.config.keybindings.remove(action_id.key()).is_some() {
        ws.reapply_keybindings(cx);
        ws.persist_config_async(cx);
        ws.set_info(tr!("settings.edit.shortcut_reset_to_default"));
        cx.notify();
    }
}

pub(super) fn reset_all(ws: &mut CresoWorkspace, cx: &mut Context<'_, CresoWorkspace>) {
    stop_recording(ws, cx);
    if !ws.config.keybindings.is_empty() {
        ws.config.keybindings.clear();
        ws.reapply_keybindings(cx);
        ws.persist_config_async(cx);
        ws.set_info(tr!("settings.edit.all_shortcuts_reset_to_defaults"));
        cx.notify();
    }
}
