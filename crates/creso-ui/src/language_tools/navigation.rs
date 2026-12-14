//! Code navigation from language tools: Go to Definition ([`definition`]), Find References
//! ([`find_references`]) and Rename Symbol ([`rename`]).
//!
//! Nothing runs until the user asks: the commands send one request to the tool that follows the
//! focused file, after its waiting edits. Without such a tool, Go to Definition uses the symbol
//! index as before and the other commands say that no extension offers them.

pub(crate) mod apply;
pub(crate) mod definition;
mod find_references;
pub(crate) mod references;
mod references_view;
pub(crate) mod rename;
pub(crate) mod rename_plan;
mod rename_view;
pub(crate) mod text;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use creso_core::DocumentId;
use creso_extension_api::language::Locations;
use creso_extensions::language_tools::{Navigation, PositionRequest};
use gpui_kit::component::input::Rope;
use gpui_kit::{Action, AnyElement, App, Context, Entity, IntoElement as _, Subscription, Task};

pub(crate) use self::find_references::on_find_references;
pub(crate) use self::references_view::ReferencesView;
pub(crate) use self::rename::on_rename_symbol;
use self::rename_view::{RenameInput, RenamePreview};
use super::worker::Command;
use crate::workspace::CresoWorkspace;

/// Lists the references of the symbol at the cursor.
#[derive(Action, Clone, Default, PartialEq, Eq)]
#[action(namespace = creso, no_json)]
pub(crate) struct FindReferences;

/// Renames the symbol at the cursor across files.
#[derive(Action, Clone, Default, PartialEq, Eq)]
#[action(namespace = creso, no_json)]
pub(crate) struct RenameSymbol;

/// The answer to a definitions or references request.
pub(crate) type LocateReply = async_channel::Receiver<Result<Option<Locations>, String>>;

/// The request of the last navigation command of a window; replacing or dropping it cancels
/// the request.
#[derive(Default)]
pub(crate) struct NavigationState {
    request: Option<Task<()>>,
}

/// A navigation overlay.
pub(crate) enum NavigationModal {
    References {
        view: Entity<ReferencesView>,
        _subscription: Subscription,
    },
    RenameInput {
        view: Entity<RenameInput>,
        _subscription: Subscription,
    },
    RenamePreview {
        view: Entity<RenamePreview>,
        _subscription: Subscription,
    },
}

impl NavigationModal {
    /// The overlay's view.
    pub(crate) fn element(&self) -> AnyElement {
        match self {
            Self::References { view, .. } => view.clone().into_any_element(),
            Self::RenameInput { view, .. } => view.clone().into_any_element(),
            Self::RenamePreview { view, .. } => view.clone().into_any_element(),
        }
    }

    /// Moves the selection of a list (↑↓).
    pub(crate) fn move_selection(&self, delta: isize, cx: &mut App) {
        match self {
            Self::References { view, .. } => {
                view.update(cx, |view, cx| view.move_selection(delta, cx));
            }
            Self::RenamePreview { view, .. } => {
                view.update(cx, |view, cx| view.move_selection(delta, cx));
            }
            Self::RenameInput { .. } => {}
        }
    }
}

/// A sent definitions or references request.
pub(crate) struct Sent {
    pub(crate) reply: LocateReply,
    pub(crate) extension: Arc<str>,
    /// The document's text at the request's revision.
    pub(crate) text: Rope,
}

/// Sends `feature` at `offset` to the tool that follows `doc_id`, after its waiting edits.
/// `None` when no tool offers it there.
pub(crate) fn send_locate(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    feature: Navigation,
    offset: usize,
    cx: &App,
) -> Option<Sent> {
    let slot = ws.editors.get_mut(&doc_id)?;
    let text = slot.state.read(cx).text().clone();
    let tools = slot.language.as_mut()?;
    if !tools.host.offers(tools.document, feature) {
        return None;
    }
    if tools.has_pending() {
        super::send_pending(tools, doc_id, text.clone());
    }
    let (reply, receiver) = async_channel::bounded(1);
    let request = PositionRequest {
        document: tools.document,
        revision: tools.diagnostics.revision(),
        offset,
    };
    tools.send(Command::Locate {
        feature,
        request,
        text: text.clone(),
        reply,
    });
    Some(Sent {
        reply: receiver,
        extension: Arc::clone(&tools.extension),
        text,
    })
}

/// The handle and revision of the tool that follows `doc_id`. Every edit raises the revision
/// when it is made, also before it is sent, so an unchanged revision means unchanged text.
pub(crate) fn tool_revision(ws: &CresoWorkspace, doc_id: DocumentId) -> Option<(u64, u64)> {
    let tools = ws.editors.get(&doc_id)?.language.as_ref()?;
    Some((tools.document, tools.diagnostics.revision()))
}

/// Whether the tool that follows `doc_id` offers `feature`; `None` for rename.
pub(crate) fn offers(ws: &CresoWorkspace, doc_id: DocumentId, feature: Option<Navigation>) -> bool {
    ws.editors
        .get(&doc_id)
        .and_then(|slot| slot.language.as_ref())
        .is_some_and(|tools| {
            feature.map_or_else(
                || tools.host.offers_rename(tools.document),
                |feature| tools.host.offers(tools.document, feature),
            )
        })
}

/// Texts of the open documents among `paths`, by path.
pub(crate) fn open_texts<'a>(
    ws: &CresoWorkspace,
    paths: impl IntoIterator<Item = &'a str>,
    cx: &App,
) -> HashMap<String, Rope> {
    let mut open = HashMap::new();
    for path in paths {
        if open.contains_key(path) {
            continue;
        }
        if let Some(slot) = ws
            .tabs
            .document_id_for_path(Path::new(path))
            .and_then(|doc_id| ws.editors.get(&doc_id))
        {
            open.insert(path.to_owned(), slot.state.read(cx).text().clone());
        }
    }
    open
}

/// The project root, for labels of paths inside it.
pub(crate) fn project_root(ws: &CresoWorkspace) -> Option<PathBuf> {
    ws.explorer.tree.as_ref().map(|tree| tree.root_path.clone())
}

/// The focused editor and its cursor.
fn focused_cursor(ws: &CresoWorkspace, cx: &App) -> Option<(DocumentId, usize)> {
    let doc_id = ws.active_focused_doc_id()?;
    let slot = ws.editors.get(&doc_id)?;
    Some((doc_id, slot.state.read(cx).cursor()))
}

/// Starts `task` as the window's navigation request, cancelling an earlier one.
fn track(ws: &mut CresoWorkspace, task: Task<()>) {
    ws.symbols.navigation.request = Some(task);
}

/// Menu items for the editor's context menu: Find References and Rename Symbol when the tool
/// of `doc_id` offers them.
pub(crate) fn add_menu_items(
    ws: &CresoWorkspace,
    menu: gpui_kit::component::native_menu::NativeMenu,
    doc_id: DocumentId,
) -> gpui_kit::component::native_menu::NativeMenu {
    let references = offers(ws, doc_id, Some(Navigation::References));
    let rename = offers(ws, doc_id, None);
    if !references && !rename {
        return menu;
    }
    let mut menu = menu.separator();
    if references {
        menu = menu.menu("Find References", Box::new(FindReferences));
    }
    if rename {
        menu = menu.menu("Rename Symbol", Box::new(RenameSymbol));
    }
    menu
}

/// Palette command: Find References.
pub(crate) fn find_references_command(
    ws: &mut CresoWorkspace,
    window: &mut gpui_kit::Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    on_find_references(ws, &FindReferences, window, cx);
}

/// Palette command: Rename Symbol.
pub(crate) fn rename_symbol_command(
    ws: &mut CresoWorkspace,
    window: &mut gpui_kit::Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    on_rename_symbol(ws, &RenameSymbol, window, cx);
}

#[cfg(test)]
mod tests;
