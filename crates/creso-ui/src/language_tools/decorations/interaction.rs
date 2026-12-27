//! What the user does with decorations: clicking a gutter icon or hint runs the set's command,
//! resting the pointer on one shows its tooltip, the status bar menu turns sets off and on, and
//! Settings turns the feature off.
//!
//! Every entry point returns at once for editors without decorations.

use std::rc::Rc;

use creso_extensions::language_tools::ItemData;
use gpui_kit::component::input::{EditorState, GutterColumn, InputHitArea};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::{
    Action, AnyElement, AnyTooltip, Context, IntoElement as _, MouseButton, MouseDownEvent,
    MouseMoveEvent, Pixels, Point, Styled as _, Window, canvas, point, px,
};

use super::EditorDecorations;
use super::providers::{Shared, gutter_rows};
use crate::workspace::{CresoWorkspace, EditorSlot};
use creso_core::DocumentId;

/// Turns one decoration set of an extension off or on again, everywhere.
#[derive(Action, Clone, PartialEq, Eq)]
#[action(namespace = creso, no_json)]
pub(crate) struct ToggleDecorationSet {
    pub(crate) extension: String,
    pub(crate) set: String,
}

/// The decorations of the editor of `slot`, if any.
fn decorations_of(slot: &EditorSlot) -> Option<&EditorDecorations> {
    slot.language.as_ref()?.decorations.as_ref()
}

/// The serial of the gutter icon or hint at `position`.
fn item_at(
    editor: &EditorState,
    shared: &std::cell::RefCell<Shared>,
    position: Point<Pixels>,
) -> Option<u64> {
    let hit = editor.hit_test(position)?;
    match hit.area {
        InputHitArea::Gutter {
            column: Some(GutterColumn::Icons),
            ..
        } if !hit.spacer => {
            let row = hit.row?;
            let shared = shared.try_borrow().ok()?;
            gutter_rows(&shared.model, &shared.text, row..row + 1)
                .first()
                .map(|(_, _, serial)| *serial)
        }
        InputHitArea::Text { .. } => editor.inline_hint_at(position).map(|hint| hint.id),
        _ => None,
    }
}

/// What a click on the item `serial` runs: the extension, its command and the item's id.
fn click_target(decorations: &EditorDecorations, serial: u64) -> Option<(String, String, String)> {
    let shared = decorations.shared();
    let (set, item) = shared.model.item(serial)?;
    let command = set.command.clone()?;
    let id = match &item.data {
        ItemData::Gutter(gutter) => gutter.id.clone(),
        ItemData::Hint(hint) => hint.id.clone(),
        ItemData::Background(_) | ItemData::Underline(..) => None,
    }?;
    Some((decorations.extension_id().to_owned(), command, id))
}

/// The tooltip of the item `serial`.
fn tooltip_of(decorations: &EditorDecorations, serial: u64) -> Option<String> {
    let shared = decorations.shared();
    let (_, item) = shared.model.item(serial)?;
    match &item.data {
        ItemData::Gutter(gutter) => gutter.tooltip.clone(),
        ItemData::Hint(hint) => hint.tooltip.clone(),
        ItemData::Background(_) | ItemData::Underline(..) => None,
    }
}

/// A left click in the editor of `doc_id`: on a clickable gutter icon or hint it runs the
/// set's command with the item's id and returns `true`, so the editor ignores the click.
pub(crate) fn on_editor_mouse_down(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    event: &MouseDownEvent,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) -> bool {
    if event.button != MouseButton::Left || event.modifiers.modified() {
        return false;
    }
    let Some(slot) = ws.editors.get(&doc_id) else {
        return false;
    };
    let Some(decorations) = decorations_of(slot) else {
        return false;
    };
    let target = item_at(slot.state.read(cx), &decorations.shared, event.position)
        .and_then(|serial| click_target(decorations, serial));
    let Some((extension, command, item)) = target else {
        return false;
    };
    ws.run_addon_command_for_item(&extension, command, item, window, cx);
    true
}

/// The pointer moved over the editor of `doc_id`: remember the item under it when it has a
/// tooltip, and redraw only when that changes.
pub(crate) fn on_editor_mouse_move(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    event: &MouseMoveEvent,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let Some(slot) = ws.editors.get_mut(&doc_id) else {
        return;
    };
    let Some(decorations) = slot
        .language
        .as_ref()
        .and_then(|tools| tools.decorations.as_ref())
    else {
        return;
    };
    let hovered = item_at(slot.state.read(cx), &decorations.shared, event.position)
        .filter(|serial| tooltip_of(decorations, *serial).is_some());
    if let Some(decorations) = slot
        .language
        .as_mut()
        .and_then(|tools| tools.decorations.as_mut())
        && decorations.hovered != hovered
    {
        decorations.hovered = hovered;
        cx.notify();
    }
}

/// The tooltip of the gutter icon or hint under the pointer, while there is one.
pub(crate) fn render_tooltip(slot: &EditorSlot) -> Option<AnyElement> {
    let decorations = decorations_of(slot)?;
    let serial = decorations.hovered?;
    let text = tooltip_of(decorations, serial)?;
    let editor = slot.state.downgrade();
    let shared = Rc::clone(&decorations.shared);
    Some(
        canvas(
            move |_, window, cx| {
                let popup = Tooltip::new(text.clone()).build(window, cx);
                let editor = editor.clone();
                let shared = Rc::clone(&shared);
                window.set_tooltip(AnyTooltip {
                    view: popup,
                    mouse_position: window.mouse_position() + point(px(8.), px(12.)),
                    check_visible_and_update: Rc::new(move |_, window, cx| {
                        let Some(editor) = editor.upgrade() else {
                            return false;
                        };
                        item_at(editor.read(cx), &shared, window.mouse_position()) == Some(serial)
                    }),
                });
            },
            |_, (), _, _| {},
        )
        .absolute()
        .size_0()
        .into_any_element(),
    )
}

/// Status bar menu entries: every decoration set shown in an open editor, and every set the
/// user turned off for an extension that decorates in this window.
pub(crate) fn decoration_menu_entries(
    ws: &CresoWorkspace,
) -> Vec<(String, bool, ToggleDecorationSet)> {
    let mut entries: Vec<(String, bool, ToggleDecorationSet)> = Vec::new();
    let mut push = |extension: &str, name: &str, set: &str, title: &str, shown: bool| {
        if entries
            .iter()
            .any(|(_, _, action)| action.extension == extension && action.set == set)
        {
            return;
        }
        entries.push((
            format!("{name}: {title}"),
            shown,
            ToggleDecorationSet {
                extension: extension.to_owned(),
                set: set.to_owned(),
            },
        ));
    };
    for slot in ws.editors.values() {
        let Some(tools) = slot.language.as_ref() else {
            continue;
        };
        let Some(decorations) = tools.decorations.as_ref() else {
            continue;
        };
        for (set, title) in decorations.set_titles() {
            push(
                decorations.extension_id(),
                &tools.extension,
                &set,
                &title,
                true,
            );
        }
    }
    for host in &ws.extensions.language_tools.hosts {
        if !host.tools.decorations_enabled() {
            continue;
        }
        let extension = host.tools.extension_id();
        for set in ws.config.hidden_decoration_sets(extension) {
            push(extension, &host.name, &set, &set, false);
        }
    }
    entries
}

/// Flips a decoration set off or on. Off removes it from every editor at once; on asks the
/// extension again for the files it follows.
pub(crate) fn toggle_decoration_set(
    ws: &mut CresoWorkspace,
    action: &ToggleDecorationSet,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let hidden = !ws
        .config
        .extension_decorations_hidden(&action.extension, &action.set);
    ws.config
        .set_extension_decorations_hidden(&action.extension, &action.set, hidden);
    ws.persist_config_async(cx);
    let sets = ws.config.hidden_decoration_sets(&action.extension);
    let Some(host) = ws
        .extensions
        .language_tools
        .hosts
        .iter()
        .find(|host| host.tools.extension_id() == action.extension)
        .map(|host| std::sync::Arc::clone(&host.tools))
    else {
        cx.notify();
        return;
    };
    host.set_hidden_decorations(sets);
    if hidden {
        for slot in ws.editors.values_mut() {
            let editor = slot.state.clone();
            if let Some(decorations) = slot
                .language
                .as_mut()
                .filter(|tools| std::sync::Arc::ptr_eq(&tools.host, &host))
                .and_then(|tools| tools.decorations.as_mut())
                && decorations.remove_set(&action.set)
            {
                decorations.redraw(&editor, cx);
            }
        }
    } else {
        // Open the files again so the extension publishes the set it skipped.
        let followed = super::super::hosts::reattach_list(ws, &host);
        super::super::detach_host(ws, &host, cx);
        for doc_id in followed {
            super::super::attach(ws, doc_id, cx);
        }
    }
    cx.notify();
}

/// Turns Settings → Editor → Extension decorations on or off. The sessions start again, since
/// decorations are agreed on in their handshake.
pub(crate) fn toggle_setting(ws: &mut CresoWorkspace, cx: &mut Context<'_, CresoWorkspace>) {
    ws.config.extension_decorations = !ws.config.extension_decorations;
    super::super::rebuild(ws, cx);
    ws.persist_config_async(cx);
    ws.set_info(if ws.config.extension_decorations {
        tr!("language_tools.interaction.extension_decorations_on")
    } else {
        tr!("language_tools.interaction.extension_decorations_off")
    });
    cx.notify();
}
