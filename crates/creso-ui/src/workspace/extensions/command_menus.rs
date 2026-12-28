//! Extension commands in the Explorer, tab, and editor context menus, in the command palette,
//! and on their shortcuts, filtered by their `when` conditions.
//!
//! The commands with menus are collected once per inventory. Menus evaluate the conditions when
//! they open; no extension process starts until a command runs.

use std::path::Path;
use std::sync::Arc;

use creso_core::{DocumentId, LanguageId};
use creso_extensions::addons::command_menus::{CommandPlacement, MenuLocation};
use creso_extensions::addons::{AddonRuntime, InstalledAddon};
use creso_extensions::editor_api::Target;
use creso_extensions::views::{MenuTarget, WindowContext};
use creso_kit::component::native_menu::NativeMenu;
use creso_kit::{App, Context, Window};

use super::super::CresoWorkspace;
use super::store::matches_query;
use crate::actions::extension_keys;
use crate::actions::{ExtensionShortcut, RunExtensionCommand};
use crate::modals::QuickOpenItem;

/// A command of an enabled extension that is listed in at least one context menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MenuCommand {
    addon: String,
    command: String,
    /// "Extension: Command", as the menus show it.
    title: String,
    placement: CommandPlacement,
}

/// Whether the runtime runs commands of a native extension.
const fn is_extension(addon: &InstalledAddon) -> bool {
    addon.enabled && matches!(addon.runtime, Some(AddonRuntime::Extension(_)))
}

/// The menu commands of `installed`, built once per inventory.
pub(super) fn menu_commands(installed: &[InstalledAddon]) -> Arc<[MenuCommand]> {
    installed
        .iter()
        .filter(|addon| is_extension(addon))
        .flat_map(|addon| {
            addon.manifest.commands.iter().filter_map(|command| {
                let placement = CommandPlacement::of(command);
                (!placement.menus.is_empty()).then(|| MenuCommand {
                    addon: addon.manifest.id.clone(),
                    command: command.id.clone(),
                    title: format!("{}: {}", addon.manifest.name, command.label),
                    placement,
                })
            })
        })
        .collect()
}

/// The commands of the enabled extensions, for Settings → Keybindings and the keymap.
fn extension_shortcuts(installed: &[InstalledAddon]) -> Vec<ExtensionShortcut> {
    installed
        .iter()
        .filter(|addon| is_extension(addon))
        .flat_map(|addon| {
            addon
                .manifest
                .commands
                .iter()
                .map(|command| ExtensionShortcut {
                    id: ExtensionShortcut::id_for(&addon.manifest.id, &command.id),
                    addon: addon.manifest.id.clone(),
                    command: command.id.clone(),
                    extension: addon.manifest.name.clone(),
                    label: command.label.clone(),
                    default_key: CommandPlacement::of(command).keybinding,
                })
        })
        .collect()
}

/// Binds the extension shortcuts again when the commands of the enabled extensions changed.
/// The list is shared by all windows, so only the first window that sees a change rebinds.
pub(super) fn publish_shortcuts(ws: &CresoWorkspace, cx: &mut Context<'_, CresoWorkspace>) {
    if extension_keys::set(extension_shortcuts(ws.extensions.addons.installed())) {
        ws.reapply_keybindings(cx);
    }
}

/// The item a menu belongs to, as conditions and the command see it.
fn menu_target(path: &Path, is_folder: bool) -> MenuTarget {
    MenuTarget {
        path: path.to_string_lossy().into_owned(),
        is_folder,
        language: if is_folder {
            String::new()
        } else {
            LanguageId::from_path(path).syntax_key().to_owned()
        },
    }
}

/// Appends a section of `commands` in `menu_location` that apply in `context`.
fn add_section(
    menu: NativeMenu,
    commands: &[MenuCommand],
    menu_location: MenuLocation,
    context: &WindowContext,
) -> NativeMenu {
    let target = context
        .target
        .as_ref()
        .map(|target| Target::new(target.path.clone(), target.is_folder));
    let mut matching = commands
        .iter()
        .filter(|command| {
            command.placement.in_menu(menu_location) && command.placement.applies(context)
        })
        .peekable();
    if matching.peek().is_none() {
        return menu;
    }
    matching.fold(menu.separator(), |menu, command| {
        menu.menu(
            command.title.clone(),
            Box::new(RunExtensionCommand {
                addon: command.addon.clone(),
                command: command.command.clone(),
                target: target.clone(),
                from_shortcut: false,
            }),
        )
    })
}

/// Adds the extension commands for the Explorer item or tab at `path`.
pub(crate) fn add_item_commands(
    ws: &CresoWorkspace,
    menu: NativeMenu,
    menu_location: MenuLocation,
    path: &Path,
    is_folder: bool,
) -> NativeMenu {
    let commands = &ws.extensions.addons.menu_commands;
    if !commands
        .iter()
        .any(|command| command.placement.in_menu(menu_location))
    {
        return menu;
    }
    let mut context = super::views::window_context(ws);
    context.target = Some(menu_target(path, is_folder));
    add_section(menu, commands, menu_location, &context)
}

/// Adds the extension commands for the file tab of `path`.
pub(crate) fn add_tab_commands(ws: &CresoWorkspace, menu: NativeMenu, path: &Path) -> NativeMenu {
    add_item_commands(ws, menu, MenuLocation::Tab, path, false)
}

/// Adds the extension commands of the editor menu of `doc_id` that apply with or without a
/// selection.
pub(crate) fn add_editor_commands(
    ws: &CresoWorkspace,
    menu: NativeMenu,
    doc_id: DocumentId,
    selection: bool,
) -> NativeMenu {
    let commands = &ws.extensions.addons.menu_commands;
    if !commands
        .iter()
        .any(|command| command.placement.in_menu(MenuLocation::Editor))
    {
        return menu;
    }
    let mut context = super::views::window_context(ws);
    context.selection = selection;
    context.active_file = ws.tabs.document(doc_id).and_then(|doc| {
        Some(creso_extensions::views::ActiveFile {
            path: doc.path()?.to_string_lossy().into_owned(),
            language: doc.language().syntax_key().to_owned(),
        })
    });
    add_section(menu, commands, MenuLocation::Editor, &context)
}

/// The window context with the focused editor's selection, as shortcuts and the palette see it.
fn context_with_selection(ws: &CresoWorkspace, cx: &App) -> WindowContext {
    let selection = ws
        .active_focused_doc_id()
        .and_then(|doc_id| ws.editors.get(&doc_id))
        .is_some_and(|slot| !slot.state.read(cx).selected_range().is_empty());
    WindowContext {
        selection,
        ..super::views::window_context(ws)
    }
}

pub(crate) fn on_run_extension_command(
    ws: &mut CresoWorkspace,
    action: &RunExtensionCommand,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    if action.from_shortcut {
        let Some(addon) = ws.extensions.addons.find(&action.addon) else {
            return;
        };
        let Some(command) = addon
            .manifest
            .commands
            .iter()
            .find(|command| command.id == action.command)
        else {
            return;
        };
        if CommandPlacement::of(command).is_conditional()
            && !CommandPlacement::of(command).applies(&context_with_selection(ws, cx))
        {
            ws.set_info(tr!(
                "extensions.command_menus.is_not_available_here",
                manifest = addon.manifest.name,
                command = command.label
            ));
            cx.notify();
            return;
        }
    }
    super::store::run_command(
        ws,
        &action.addon,
        action.command.clone(),
        super::store::CommandOrigin {
            target: action.target.clone(),
            item: None,
        },
        // A shortcut leaves an open dialog alone, as the built-in shortcuts do.
        !action.from_shortcut,
        window,
        cx,
    );
}

/// Commands for the palette whose label or extension matches `query` and whose conditions
/// hold in this window.
pub(crate) fn matching_addon_commands(
    ws: &CresoWorkspace,
    query: &str,
    cx: &App,
) -> Vec<QuickOpenItem> {
    let filter = query.trim_start().trim_start_matches('>').to_lowercase();
    // Only built when a command has conditions.
    let mut context = None;
    let mut matching = Vec::new();
    for addon in ws.extensions.addons.installed() {
        // Retired packages (such as Image Editor 1.0.0) keep their manifest but cannot run.
        if !addon.enabled || !addon.manifest.compatible() {
            continue;
        }
        for command in addon
            .manifest
            .commands
            .iter()
            .filter(|command| command.palette)
        {
            let label = format!("{}: {}", addon.manifest.name, command.label);
            if !matches_query(&filter, &[&label, &addon.manifest.id]) {
                continue;
            }
            let placement = CommandPlacement::of(command);
            if placement.is_conditional() {
                let context = context.get_or_insert_with(|| context_with_selection(ws, cx));
                if !placement.applies(context) {
                    continue;
                }
            }
            matching.push(QuickOpenItem::AddonCommand {
                addon_id: addon.manifest.id.clone(),
                command: command.id.clone(),
                label,
            });
        }
    }
    matching
}
