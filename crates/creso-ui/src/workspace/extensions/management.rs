//! Keep open tabs, search results and loaded branches in sync after a successful write.
mod menu;
pub(super) use menu::{actions, move_notice, new_folder};

use super::{CresoWorkspace, ExtensionFolder, ExtensionList, ExtensionRequest, ExtensionSidebar};
use creso_core::DocumentId;
use creso_extensions::{
    ExtensionError,
    protocol::{Action, Item, ItemKind, Response},
};
use creso_kit::{Context, Window};
use std::collections::{HashMap, HashSet};

pub(super) enum Change {
    Created(Option<String>, Item),
    Renamed(Item, String),
    Moved(Item, String),
    Trashed(Item),
}

impl Change {
    pub(super) fn from_result(
        operation: &ExtensionRequest,
        result: &Result<Response, ExtensionError>,
    ) -> Option<Self> {
        let ExtensionRequest::Manage(action) = operation else {
            return None;
        };
        match (action, result) {
            (Action::Create { parent, .. }, Ok(Response::Created { item })) => {
                Some(Self::Created(parent.clone(), item.clone()))
            }
            (Action::Rename { item, title, .. }, Ok(Response::Changed)) => {
                Some(Self::Renamed(item.clone(), title.clone()))
            }
            (Action::Move { item, parent, .. }, Ok(Response::Changed)) => {
                Some(Self::Moved(item.clone(), parent.clone()))
            }
            (Action::Trash { item, .. }, Ok(Response::Changed)) => {
                Some(Self::Trashed(item.clone()))
            }
            _ => None,
        }
    }

    const fn item(&self) -> &Item {
        match self {
            Self::Created(_, item)
            | Self::Renamed(item, _)
            | Self::Moved(item, _)
            | Self::Trashed(item) => item,
        }
    }

    fn update_lists(
        &self,
        root: &mut ExtensionList,
        folders: &mut HashMap<String, ExtensionFolder>,
        search: &mut ExtensionList,
    ) {
        let item = self.item();
        let tree = std::iter::once(&mut *root).chain(folders.values_mut().map(|f| &mut f.list));
        match self {
            Self::Renamed(_, title) => {
                for list in tree.chain([search]) {
                    for entry in list.items.iter_mut().filter(|entry| entry.id == item.id) {
                        entry.label.clone_from(title);
                    }
                }
            }
            Self::Trashed(_) => {
                for list in tree.chain([search]) {
                    list.remove(&item.id);
                }
                folders.remove(&item.id);
            }
            Self::Created(_, _) | Self::Moved(_, _) => {
                let parent = match self {
                    Self::Moved(_, parent) => {
                        for list in tree {
                            list.remove(&item.id);
                        }
                        Some(parent)
                    }
                    Self::Created(parent, _) => parent.as_ref(),
                    _ => return,
                };
                let target = parent.map_or(root, |parent| {
                    // A previously unopened folder still needs its first page.
                    let folder = folders
                        .entry(parent.clone())
                        .or_insert_with(|| ExtensionFolder {
                            expanded: true,
                            list: ExtensionList {
                                has_more: true,
                                ..ExtensionList::default()
                            },
                        });
                    folder.expanded = true;
                    &mut folder.list
                });
                target.items.insert(0, item.clone());
                if item.kind == ItemKind::Folder {
                    folders
                        .entry(item.id.clone())
                        .or_insert_with(|| ExtensionFolder {
                            expanded: false,
                            list: ExtensionList {
                                page: 1,
                                ..ExtensionList::default()
                            },
                        });
                }
            }
        }
    }
}

impl ExtensionList {
    fn remove(&mut self, id: &str) {
        let old_len = self.items.len();
        self.items.retain(|entry| entry.id != id);
        // After removal a row may have slipped back from the next page.
        if self.has_more && self.items.len() != old_len {
            self.page = self.page.saturating_sub(1);
        }
    }
}

impl ExtensionSidebar {
    pub(super) fn tab_for(&self, provider: &str, id: &str) -> Option<DocumentId> {
        self.documents.iter().find_map(|(doc_id, source)| {
            (source.extension_id == provider && source.item_id == id).then_some(*doc_id)
        })
    }

    pub(super) fn receive_list(
        &mut self,
        parent: Option<String>,
        searching: bool,
        page: u32,
        items: Vec<Item>,
        has_more: bool,
    ) {
        let list = if let Some(parent) = parent {
            &mut self
                .folders
                .entry(parent)
                .or_insert_with(|| ExtensionFolder {
                    list: ExtensionList::default(),
                    expanded: true,
                })
                .list
        } else if searching {
            &mut self.search_results
        } else {
            if page == 1 {
                self.folders.clear();
            }
            &mut self.root
        };
        if page == 1 {
            list.items = items;
        } else {
            let known: HashSet<_> = list.items.iter().map(|item| item.id.as_str()).collect();
            let new: Vec<_> = items
                .into_iter()
                .filter(|item| !known.contains(item.id.as_str()))
                .collect();
            list.items.extend(new);
        }
        list.page = page;
        list.has_more = has_more;
    }
}

fn has_pending_edits(
    ws: &mut CresoWorkspace,
    id: DocumentId,
    cx: &Context<'_, CresoWorkspace>,
) -> bool {
    ws.sync_editor_to_document(id, cx);
    ws.saves.running.contains(&id)
        || ws
            .tabs
            .document(id)
            .is_some_and(creso_core::Document::is_dirty)
}

pub(super) fn show_sidebar_change(
    ws: &mut CresoWorkspace,
    provider: &str,
    change: &Change,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let item = change.item();
    let state = &mut ws.extensions;
    if state.active_id() == Some(provider) {
        change.update_lists(
            &mut state.root,
            &mut state.folders,
            &mut state.search_results,
        );
        if state
            .moving
            .as_ref()
            .is_some_and(|pending| pending.id == item.id)
        {
            state.moving = None;
        }
        cx.notify();
    }
    let Some(id) = state.tab_for(provider, &item.id) else {
        return;
    };
    match change {
        Change::Renamed(_, title) => {
            if let Some(doc) = ws.tabs.document_mut(id) {
                doc.rename_scratch(title.clone());
                ws.update_window_title(window, cx);
                cx.notify();
            }
        }
        Change::Trashed(_) => {
            // Another window or an edit typed while the request ran can still have changes.
            if has_pending_edits(ws, id, cx) {
                ws.set_error(tr!("extensions.organize.keep_edits"));
                cx.notify();
            } else {
                ws.force_close_tab(id, window, cx);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests;
