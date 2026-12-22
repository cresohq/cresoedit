//! Running the commands of extensions: from a menu, the status bar or Quick Open, and again with
//! the user's answer to a dialog the command showed.

mod capture;

use std::sync::Arc;

use creso_extension_api::dialog::Answer;
use creso_extensions::addons::{AddonRuntime, CommandOutcome, InstalledAddon};
use creso_extensions::editor_api::{CommandEffect, CommandRequest, FocusedFile, Target};
use gpui_kit::{Context, Window};

use self::capture::Capture;
use super::super::views;
use super::CresoWorkspace;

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

/// A command that is about to run.
struct Call {
    addon: String,
    command: String,
    runtime: AddonRuntime,
    origin: CommandOrigin,
    file: Option<FocusedFile>,
    project: Option<String>,
    capture: Option<Capture>,
    /// The answer to a dialog of the command, instead of a new run.
    answer: Option<Answer>,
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
    start(ws, addon_id, command, origin, None, window, cx);
}

/// Hands the user's answer to the command that showed the dialog. What it returns counts like
/// the result of the command itself.
pub(in crate::workspace::extensions) fn answer(
    ws: &mut CresoWorkspace,
    addon_id: &str,
    command: String,
    answer: Answer,
    window: &Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let origin = CommandOrigin::default();
    start(ws, addon_id, command, origin, Some(answer), window, cx);
}

fn start(
    ws: &mut CresoWorkspace,
    addon_id: &str,
    command: String,
    origin: CommandOrigin,
    answer: Option<Answer>,
    window: &Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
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
    let capture = match Capture::take(ws, access, cx) {
        Ok(capture) => capture,
        // The command waits for its answer, also when the file it was asked for is gone.
        Err(_) if answer.is_some() => None,
        Err(message) => {
            ws.set_info(message);
            cx.notify();
            return;
        }
    };
    let call = Call {
        addon: addon_id.to_owned(),
        command,
        runtime,
        origin,
        file: entry.focused_file.then(|| focused_file(ws)).flatten(),
        project: super::super::settings_sync::project_key(ws),
        capture,
        answer,
    };
    let generation = addons.generation;
    cx.spawn_in(window, async move |this, cx| {
        let (result, call) = cx
            .background_executor()
            .spawn(async move {
                let mut call = call;
                (invoke(&mut call), call)
            })
            .await;
        let _ = this.update_in(cx, |ws, window, cx| {
            // A result from before an extension change no longer counts.
            if ws.extensions.addons.generation != generation {
                return;
            }
            match result {
                Ok(outcome) => apply(ws, call, outcome, window, cx),
                Err(error) => ws.set_error(crate::user_error::user_message(
                    crate::user_error::ErrorDomain::Extension,
                    &error,
                )),
            }
            cx.notify();
        });
    })
    .detach();
}

/// Runs the command and waits for its result. Blocks.
fn invoke(call: &mut Call) -> Result<CommandOutcome, String> {
    let capture = call.capture.as_ref();
    let request = CommandRequest {
        command: &call.command,
        language: capture.map(Capture::language),
        selection: capture.and_then(Capture::selection),
        document: capture.and_then(Capture::document),
        target: call.origin.target.take(),
        item: call.origin.item.take(),
        file: call.file.take(),
        project: call.project.take(),
    };
    match (&call.runtime, call.answer.take()) {
        (AddonRuntime::Editor(plugin), _) => plugin
            .run(&request)
            .map(CommandOutcome::Editor)
            .map_err(|error| error.to_string()),
        (AddonRuntime::Extension(plugin), None) => {
            plugin.run(&request).map_err(|error| error.to_string())
        }
        (AddonRuntime::Extension(plugin), Some(answer)) => plugin
            .answer(&request, answer)
            .map_err(|error| error.to_string()),
    }
}

/// Carries out what the command returned.
fn apply(
    ws: &mut CresoWorkspace,
    call: Call,
    outcome: CommandOutcome,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let edited = |capture: Option<Capture>| capture.ok_or(capture::NOT_CAPTURED);
    let result = match outcome {
        CommandOutcome::Editor(CommandEffect::None) => Ok(()),
        CommandOutcome::Editor(CommandEffect::Message { text }) => {
            ws.set_info(text);
            Ok(())
        }
        CommandOutcome::Editor(CommandEffect::ReplaceSelection { text }) => {
            edited(call.capture).and_then(|capture| capture.replace_selection(ws, text, window, cx))
        }
        CommandOutcome::EditDocument { edits, selection } => {
            edited(call.capture).and_then(|capture| capture.edit(ws, edits, selection, window, cx))
        }
        CommandOutcome::OpenFile { path, line, column } => {
            views::host_action::open_file(ws, &call.addon, &path, (line, column), window, cx);
            Ok(())
        }
        CommandOutcome::Status(label) => {
            set_status_label(ws, &call.addon, &call.command, label);
            Ok(())
        }
        CommandOutcome::Dialog(dialog) => {
            let origin = crate::extension_dialogs::Origin::Command {
                addon: call.addon,
                command: call.command,
            };
            super::super::dialogs::show(ws, origin, dialog, window, cx);
            Ok(())
        }
    };
    if let Err(message) = result {
        ws.set_info(message);
    }
}

fn set_status_label(ws: &mut CresoWorkspace, addon: &str, command: &str, label: String) {
    let buttons = &mut ws.extensions.addons.buttons;
    let Some(index) = buttons.iter().position(|button| {
        button.addon == addon && button.command == command && button.label != label
    }) else {
        return;
    };
    if let Some(button) = Arc::make_mut(buttons).get_mut(index) {
        button.label = label;
    }
}

/// The focused file of the window, for commands that declare `focused_file`.
fn focused_file(ws: &CresoWorkspace) -> Option<FocusedFile> {
    let file = views::window_context(ws).active_file?;
    Some(FocusedFile {
        path: file.path,
        language: file.language,
    })
}
