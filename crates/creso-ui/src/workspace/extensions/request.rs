//! Which sidebar request an extension answer belongs to.

use super::{ConnectionView, CresoWorkspace, ExtensionDocument, SidebarTab};
use creso_core::{Document, DocumentId, LanguageId};
use creso_extensions::{
    ExtensionError,
    protocol::{Action, ItemKind, Response},
};
use creso_kit::{Context, Window};

pub(super) enum ExtensionRequest {
    List {
        parent: Option<String>,
        searching: bool,
        page: u32,
    },
    Open(String),
    Manage(Action),
}

impl ExtensionRequest {
    pub(super) fn from_action(action: &Action) -> Option<Self> {
        match action {
            Action::List {
                parent,
                query,
                page,
                ..
            } => Some(Self::List {
                parent: parent.clone(),
                searching: !query.is_empty(),
                page: *page,
            }),
            Action::Open { id, .. } => Some(Self::Open(id.clone())),
            Action::Create { .. }
            | Action::Rename { .. }
            | Action::Move { .. }
            | Action::Trash { .. } => Some(Self::Manage(action.clone())),
            // Saves, and actions of newer SDK versions.
            _ => None,
        }
    }

    pub(super) fn finish(
        self,
        ws: &mut CresoWorkspace,
        extension_id: String,
        result: Result<Response, ExtensionError>,
        connecting: bool,
        window: &mut Window,
        cx: &mut Context<'_, CresoWorkspace>,
    ) {
        match (self, result) {
            (Self::Manage(_), Ok(Response::Created { item })) => {
                if item.kind == ItemKind::Document && ws.sidebar_tab == SidebarTab::Extension {
                    ws.open_extension_item(&item.id, window, cx);
                }
            }
            (Self::Manage(_), Ok(Response::Changed)) => {}
            (
                Self::List {
                    parent,
                    searching,
                    page,
                },
                Ok(Response::List { items, has_more }),
            ) => {
                ws.extensions
                    .receive_list(parent, searching, page, items, has_more);
                ws.extensions.connection_view = ConnectionView::Content;
                if connecting {
                    ws.extensions
                        .secret
                        .update(cx, |input, cx| input.clean(window, cx));
                }
            }
            (
                Self::Open(item_id),
                Ok(Response::Document {
                    title,
                    language,
                    text,
                    revision,
                }),
            ) => {
                if ws.sidebar_tab != SidebarTab::Extension {
                    return;
                }
                let source = ExtensionDocument {
                    extension_id,
                    item_id,
                    revision,
                    close_after_save: false,
                };
                let language =
                    LanguageId::from_path(std::path::Path::new(&format!("document.{language}")));
                let doc = Document::new_scratch(DocumentId::new(0), title, language, &text);
                ws.git.clear_active_diff();
                let doc_id = ws.register_doc_in_focused_pane(doc, true, false, window, cx);
                ws.extensions.documents.insert(doc_id, source);
                ws.update_window_title(window, cx);
            }
            (_, Err(error)) => {
                if matches!(error, ExtensionError::Credentials(_)) {
                    ws.extensions.connection_view = ConnectionView::Required;
                }
                ws.extensions.error = Some(error.to_string());
            }
            _ => {
                let error = tr!("extensions.extensions.the_extension_returned_an_unexpected");
                ws.extensions.error = Some(error.into());
            }
        }
        cx.notify();
    }
}
