use std::ops::Range;
use std::sync::Arc;

use creso_core::DocumentId;
use creso_extensions::addons::{AddonRuntime, CommandOutcome, EditorAccess, InstalledAddon};
use creso_extensions::editor_api::{CommandEffect, CommandRequest, FocusedFile, Target};
use gpui_kit::{Context, EntityId, SharedString, Window};

use super::CresoWorkspace;

const MAX_SELECTION_BYTES: usize = 32 * 1024;

struct CommandSelection {
    doc_id: DocumentId,
    editor_id: EntityId,
    revision: u64,
    range: Range<usize>,
    text: String,
    language: &'static str,
}

/// Where a command was chosen: the Explorer item or tab, or the clicked decoration item.
#[derive(Clone, Debug, Default)]
pub(crate) struct CommandOrigin {
    pub(crate) target: Option<Target>,
    pub(crate) item: Option<String>,
}

/// Built once per inventory and shared with the retained status bar.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct StatusCommand {
    pub(crate) addon: String,
    pub(crate) command: String,
    pub(crate) label: String,
    pub(crate) tooltip: String,
}

pub(super) fn status_commands(installed: &[InstalledAddon]) -> Arc<[StatusCommand]> {
    installed
        .iter()
        .filter(|addon| matches!(addon.runtime, Some(AddonRuntime::Extension(_))))
        .flat_map(|addon| {
            addon.manifest.commands.iter().filter_map(|command| {
                Some(StatusCommand {
                    label: command.status_label.clone()?,
                    addon: addon.manifest.id.clone(),
                    command: command.id.clone(),
                    tooltip: format!("{}: {}", addon.manifest.name, command.label),
                })
            })
        })
        .collect()
}

pub(in crate::workspace::extensions) fn run(
    ws: &mut CresoWorkspace,
    addon_id: &str,
    command: String,
    origin: CommandOrigin,
    dismiss_modal: bool,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    if dismiss_modal {
        ws.dismiss_modal(window, cx);
    }
    let addons = &ws.extensions.addons;
    let Some(addon) = addons.find(addon_id).filter(|addon| addon.enabled) else {
        return;
    };
    let Some(entry) = addon
        .manifest
        .commands
        .iter()
        .find(|entry| entry.id == command)
    else {
        return;
    };
    let Some(runtime @ (AddonRuntime::Editor(_) | AddonRuntime::Extension(_))) =
        addon.runtime.clone()
    else {
        return;
    };
    let access = entry.access.unwrap_or(addon.manifest.editor_access);
    let addon_id = addon_id.to_owned();
    let selection = match capture_addon_selection(ws, access, cx) {
        Ok(selection) => selection,
        Err(message) => {
            ws.set_info(message);
            cx.notify();
            return;
        }
    };
    let file = entry.focused_file.then(|| focused_file(ws)).flatten();
    let generation = addons.generation;
    cx.spawn_in(window, async move |this, cx| {
        let (result, selection, command) = cx
            .background_executor()
            .spawn(async move {
                let request = CommandRequest {
                    command: &command,
                    language: selection.as_ref().map(|context| context.language),
                    selection: selection.as_ref().map(|context| context.text.as_str()),
                    target: origin.target,
                    item: origin.item,
                    file,
                };
                let result = match runtime {
                    AddonRuntime::Editor(plugin) => plugin
                        .run(&request)
                        .map(CommandOutcome::Editor)
                        .map_err(|error| error.to_string()),
                    AddonRuntime::Extension(plugin) => {
                        plugin.run(&request).map_err(|error| error.to_string())
                    }
                };
                (result, selection, command)
            })
            .await;
        let _ = this.update_in(cx, |ws, window, cx| {
            if ws.extensions.addons.generation == generation {
                match result {
                    Ok(CommandOutcome::Editor(effect)) => {
                        apply_addon_effect(ws, effect, access, selection, window, cx);
                    }
                    Ok(CommandOutcome::Status(label)) => {
                        let buttons = &mut ws.extensions.addons.buttons;
                        let Some(index) = buttons.iter().position(|button| {
                            button.addon == addon_id
                                && button.command == command
                                && button.label != label
                        }) else {
                            return;
                        };
                        if let Some(button) = Arc::make_mut(buttons).get_mut(index) {
                            button.label = label;
                        }
                    }
                    Ok(CommandOutcome::Dialog(dialog)) => {
                        let origin = crate::extension_dialogs::Origin::Command {
                            addon: addon_id,
                            command,
                        };
                        super::super::dialogs::show(ws, origin, dialog, window, cx);
                    }
                    Err(error) => ws.set_error(crate::user_error::user_message(
                        crate::user_error::ErrorDomain::Extension,
                        &error,
                    )),
                }
                cx.notify();
            }
        });
    })
    .detach();
}

/// The focused file of the window, for commands that declare `focused_file`.
fn focused_file(ws: &CresoWorkspace) -> Option<FocusedFile> {
    let file = super::super::views::window_context(ws).active_file?;
    Some(FocusedFile {
        path: file.path,
        language: file.language,
    })
}

fn capture_addon_selection(
    ws: &CresoWorkspace,
    access: EditorAccess,
    cx: &Context<'_, CresoWorkspace>,
) -> Result<Option<CommandSelection>, &'static str> {
    if access == EditorAccess::None {
        return Ok(None);
    }
    let doc_id = ws
        .active_focused_doc_id()
        .ok_or("Open an editor to run this add-on command")?;
    let (slot, document) = ws
        .editors
        .get(&doc_id)
        .zip(ws.tabs.document(doc_id))
        .ok_or("Open an editor to run this add-on command")?;
    let editor = slot.state.read(cx);
    let range = editor.selected_range();
    if range.len() > MAX_SELECTION_BYTES {
        return Err("Select less text to run this add-on command");
    }
    Ok(Some(CommandSelection {
        doc_id,
        editor_id: slot.state.entity_id(),
        revision: slot.revision,
        range,
        text: editor.selected_text().to_string(),
        language: document.language().syntax_key(),
    }))
}

fn apply_addon_effect(
    ws: &mut CresoWorkspace,
    effect: CommandEffect,
    access: EditorAccess,
    selection: Option<CommandSelection>,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    match effect {
        CommandEffect::None => {}
        CommandEffect::Message { text } => ws.set_info(text),
        CommandEffect::ReplaceSelection { text } => {
            let Some(selection) = selection.filter(|_| access == EditorAccess::EditSelection)
            else {
                ws.set_error("This add-on does not have permission to edit the selection");
                return;
            };
            let Some(slot) = ws.editors.get(&selection.doc_id).filter(|slot| {
                slot.revision == selection.revision && slot.state.entity_id() == selection.editor_id
            }) else {
                ws.set_info("The document changed while the add-on was running");
                return;
            };
            slot.state.update(cx, |editor, cx| {
                editor.set_selected_range(selection.range, cx);
                editor.replace(SharedString::from(text), window, cx);
            });
        }
    }
}
