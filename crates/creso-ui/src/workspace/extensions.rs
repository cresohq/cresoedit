//! Workspace state and document lifecycle for native extension panels.

mod broadcast;
pub(crate) mod command_menus;
pub(super) mod custom_editors;
pub(super) mod dialogs;
pub(super) use broadcast::watch_inventory;
mod request;
mod saved_documents;
use creso_ui_shared::localized_input::LocalizedPlaceholder as _;
use request::ExtensionRequest;
#[cfg(all(test, unix))]
pub(crate) use saved_documents::hooks as saved_document_hooks;
pub(super) use saved_documents::watch_saved_documents;
mod panel;
mod sessions;
pub(crate) mod settings_sync;
mod store;
pub(super) use store::StatusCommand;
pub(crate) use store::agent as agent_extensions;
pub(crate) use store::batch as addon_store;
pub(super) use store::update_ui::render_toast as render_extension_update_toast;
mod language_tools;
#[cfg(all(test, not(target_os = "linux")))]
mod perf;
mod targets;
pub(crate) mod views;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use creso_core::{Document, DocumentId, LanguageId, LineEnding};
use creso_extensions::protocol::{Action, Item, Response};
use creso_extensions::{Catalog, Extension, ExtensionError, ExtensionStore};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    AnyElement, App, AppContext, AsyncApp, Context, Entity, Focusable as _, IntoElement as _,
    StyleRefinement, Styled as _, Subscription, Window,
};

use super::{CresoWorkspace, SidebarTab};

struct ExtensionDocument {
    extension_id: String,
    item_id: String,
    revision: String,
    close_after_save: bool,
}

#[derive(PartialEq, Eq)]
enum ConnectionView {
    Content,
    Setup,
    Required,
}

#[derive(Default)]
struct ExtensionList {
    items: Vec<Item>,
    page: u32,
    has_more: bool,
}

struct ExtensionFolder {
    list: ExtensionList,
    expanded: bool,
}

pub(crate) struct ExtensionSidebar {
    catalog: Catalog,
    addons: store::Addons,
    discovery_error: Option<String>,
    discovering: bool,
    active: Option<String>,
    root: ExtensionList,
    folders: HashMap<String, ExtensionFolder>,
    search_results: ExtensionList,
    query: String,
    error: Option<String>,
    busy: bool,
    request: u64,
    connection_view: ConnectionView,
    search: Entity<InputState>,
    secret: Entity<InputState>,
    _search_sub: Subscription,
    documents: HashMap<DocumentId, ExtensionDocument>,
    /// Video tabs (built in, a viewer without a text buffer).
    pub(super) videos: super::video_view::VideoTabs,
    /// File-backed and shared text editors contributed by extensions.
    pub(super) custom_editors: super::custom_editor::CustomEditorTabs,
    /// The sessions of this window: one per extension, shared by its views, editors, language
    /// tools and commands.
    pub(crate) sessions: Arc<creso_extensions::session::SessionRegistry>,
    /// Dedicated session registry for agent chat targets.
    targets: Arc<creso_extensions::session::SessionRegistry>,
    /// Status items and sidebar trees of session extensions.
    pub(super) views: views::ExtensionViews,
    /// Dialogs, toasts and progress that extensions show in this window.
    pub(super) dialogs: dialogs::ExtensionDialogs,
    /// Linters and similar tools of session extensions.
    pub(crate) language_tools: crate::language_tools::LanguageToolsState,
}

impl ExtensionSidebar {
    pub(super) fn new(window: &mut Window, cx: &mut Context<'_, CresoWorkspace>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx));
        let search_sub = cx.subscribe_in(&search, window, |this, input, event, window, cx| {
            if this.sidebar_tab == SidebarTab::Extension
                && !this.extensions.busy
                && matches!(event, InputEvent::PressEnter { .. })
            {
                let query = input.read(cx).value().trim().to_owned();
                this.search_extension(query, window, cx);
            }
        });
        let secret = cx.new(|cx| {
            InputState::new(window, cx)
                .localized_placeholder(
                    || tr!("extensions.extensions.authorization_token"),
                    window,
                    cx,
                )
                .masked(true)
        });
        let sessions = Arc::new(creso_extensions::session::SessionRegistry::default());
        let targets = Arc::new(creso_extensions::session::SessionRegistry::default());
        Self {
            catalog: Catalog::default(),
            addons: store::Addons::new(window, cx),
            discovery_error: None,
            discovering: false,
            active: None,
            root: ExtensionList::default(),
            folders: HashMap::new(),
            search_results: ExtensionList::default(),
            query: String::new(),
            error: None,
            busy: false,
            request: 0,
            connection_view: ConnectionView::Content,
            search,
            secret,
            _search_sub: search_sub,
            documents: HashMap::new(),
            videos: super::video_view::VideoTabs::default(),
            dialogs: dialogs::ExtensionDialogs::new(
                &[sessions.clone(), targets.clone()],
                window,
                cx,
            ),
            custom_editors: super::custom_editor::CustomEditorTabs::default(),
            sessions,
            targets,
            views: views::ExtensionViews::default(),
            language_tools: crate::language_tools::LanguageToolsState::default(),
        }
    }

    /// The id of the extension whose panel is (or was last) open.
    pub(super) fn active_id(&self) -> Option<&str> {
        self.active.as_deref()
    }

    pub(super) fn panel_extensions(&self) -> impl Iterator<Item = &Extension> {
        self.addons.document_providers().chain(
            self.catalog
                .extensions
                .iter()
                .filter(|extension| self.addons.find(&extension.id).is_none()),
        )
    }

    fn find_extension(&self, id: &str) -> Option<&Extension> {
        self.panel_extensions().find(|extension| extension.id == id)
    }

    fn active_extension(&self) -> Option<&Extension> {
        self.find_extension(self.active.as_deref()?)
    }

    fn receive_list(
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
            list.items.extend(items);
        }
        list.page = page;
        list.has_more = has_more;
    }

    pub(super) fn has_document(&self, doc_id: DocumentId) -> bool {
        self.documents.contains_key(&doc_id)
    }

    pub(super) fn forget_document(&mut self, doc_id: DocumentId) {
        self.documents.remove(&doc_id);
    }
}

impl CresoWorkspace {
    pub(super) fn schedule_extension_discovery(window: &Window, cx: &Context<'_, Self>) {
        cx.spawn_in(window, async move |this, cx| {
            let _ = this.update_in(cx, |ws, window, cx| ws.reload_extensions(window, cx));
        })
        .detach();
    }

    fn reload_extensions(&mut self, window: &Window, cx: &mut Context<'_, Self>) {
        self.load_addons(window, cx);
        self.extensions.discovering = true;
        self.extensions.discovery_error = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { ExtensionStore::for_user()?.discover() })
                .await;
            let _ = this.update_in(cx, |ws, window, cx| {
                ws.extensions.discovering = false;
                match result {
                    Ok(catalog) => {
                        ws.extensions.catalog = catalog;
                        if ws.sidebar_tab == SidebarTab::Extension
                            && ws.extensions.active_extension().is_none()
                        {
                            ws.open_extensions_manager(window, cx);
                        }
                    }
                    Err(error) => ws.extensions.discovery_error = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn open_extensions_folder(window: &Window, cx: &Context<'_, Self>) {
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    ExtensionStore::for_user()?
                        .ensure_folder()
                        .map(ToOwned::to_owned)
                })
                .await;
            let _ = this.update(cx, |ws, cx| {
                match result {
                    Ok(path) => cx.open_with_system(&path),
                    Err(error) => ws.extensions.discovery_error = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn open_extensions_manager(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.sidebar_tab = SidebarTab::Extensions;
        self.refresh_addon_catalog_if_needed(window, cx);
        self.extensions.request = self.extensions.request.wrapping_add(1);
        self.extensions.busy = false;
        self.extensions.active = None;
        self.extensions
            .secret
            .update(cx, |input, cx| input.clean(window, cx));
        cx.notify();
    }

    /// Opens the panel of the extension `id`, if it still contributes one.
    pub(super) fn select_extension_id(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if let Some(key) = views::model::ViewKey::from_button_id(id) {
            views::select_extension_view(self, key, window, cx);
        } else if let Some(extension) = self.extensions.find_extension(id).cloned() {
            self.select_extension(&extension, window, cx);
        }
    }

    fn select_extension(
        &mut self,
        extension: &Extension,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.extensions.views.active_tree = None;
        if self.extensions.active.as_ref() == Some(&extension.id) {
            self.sidebar_tab = SidebarTab::Extension;
            cx.notify();
            return;
        }
        self.open_extensions_manager(window, cx);
        self.sidebar_tab = SidebarTab::Extension;
        self.extensions.active = Some(extension.id.clone());
        self.extensions.root = ExtensionList::default();
        self.extensions.folders.clear();
        self.extensions.search_results = ExtensionList::default();
        self.extensions.query.clear();
        self.extensions.connection_view = ConnectionView::Content;
        self.extensions.search.update(cx, |input, cx| {
            input.clean(window, cx);
            input.set_placeholder(
                extension.search_placeholder.clone().unwrap_or_default(),
                window,
                cx,
            );
        });
        self.list_extension_items(None, 1, window, cx);
    }

    fn search_extension(&mut self, query: String, window: &Window, cx: &mut Context<'_, Self>) {
        self.extensions.query = query;
        self.extensions.search_results = ExtensionList::default();
        self.extensions.error = None;
        if self.extensions.query.is_empty() && self.extensions.root.page > 0 {
            cx.notify();
            return;
        }
        self.list_extension_items(None, 1, window, cx);
    }

    fn toggle_extension_folder(&mut self, id: &str, window: &Window, cx: &mut Context<'_, Self>) {
        if let Some(folder) = self.extensions.folders.get_mut(id) {
            folder.expanded = !folder.expanded;
            cx.notify();
        } else if !self.extensions.busy {
            self.list_extension_items(Some(id.into()), 1, window, cx);
        }
    }

    fn list_extension_items(
        &mut self,
        parent: Option<String>,
        page: u32,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        let query = if parent.is_none() {
            self.extensions.query.clone()
        } else {
            String::new()
        };
        let action = Action::list(parent, query, page);
        self.request_extension(action, None, window, cx);
    }

    fn request_extension(
        &mut self,
        action: Action,
        secret: Option<String>,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(extension) = self.extensions.active_extension().cloned() else {
            return;
        };
        if self.extensions.busy {
            return;
        }
        let Some(operation) = ExtensionRequest::from_action(&action) else {
            return;
        };
        self.extensions.busy = true;
        self.extensions.error = None;
        self.extensions.request = self.extensions.request.wrapping_add(1);
        let request = self.extensions.request;
        let generation = self.addon_generation();
        let connecting = secret.is_some();
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let target = extension.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    let store = ExtensionStore::for_user()?;
                    secret.map_or_else(
                        || store.call(&target, action),
                        |secret| store.connect(&target, &secret),
                    )
                })
                .await;
            let _ = this.update_in(cx, |ws, window, cx| {
                if ws.extensions.request != request {
                    return;
                }
                ws.extensions.busy = false;
                if ws.addon_generation() != generation {
                    ws.extensions.error =
                        Some(tr!("extensions.extensions.extensions_changed_please_retry").into());
                    cx.notify();
                    return;
                }
                match (operation, result) {
                    (
                        ExtensionRequest::List {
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
                        ExtensionRequest::Open(item_id),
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
                            extension_id: extension.id,
                            item_id,
                            revision,
                            close_after_save: false,
                        };
                        let language = LanguageId::from_path(std::path::Path::new(&format!(
                            "document.{language}"
                        )));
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
                        let error =
                            tr!("extensions.extensions.the_extension_returned_an_unexpected");
                        ws.extensions.error = Some(error.into());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn open_extension_item(&mut self, id: &str, window: &mut Window, cx: &mut Context<'_, Self>) {
        let existing = self
            .extensions
            .documents
            .iter()
            .find_map(|(doc_id, source)| {
                (Some(&source.extension_id) == self.extensions.active.as_ref()
                    && source.item_id == id)
                    .then_some(*doc_id)
            });
        if let Some(doc_id) = existing {
            self.activate_open_tab(doc_id, window, cx);
        } else {
            self.request_extension(Action::open(id), None, window, cx);
        }
    }

    pub(super) fn save_extension_document(
        &mut self,
        doc_id: DocumentId,
        close_after: bool,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(source) = self.extensions.documents.get(&doc_id) else {
            return;
        };
        let Some(extension) = self
            .extensions
            .find_extension(&source.extension_id)
            .cloned()
        else {
            self.set_error(tr!(
                "extensions.extensions.reinstall_the_extension_to_save_this"
            ));
            cx.notify();
            return;
        };
        let Some(source) = self.extensions.documents.get_mut(&doc_id) else {
            return;
        };
        let Some(doc) = self.tabs.document(doc_id) else {
            return;
        };
        source.close_after_save |= close_after;
        if !self.saves.running.insert(doc_id) {
            self.saves.resave_needed.insert(doc_id);
            return;
        }
        let snapshot = doc.text_snapshot();
        let line_ending = doc.line_ending();
        let text: Arc<str> = doc.text().into();
        let action = Action::save(
            source.item_id.clone(),
            source.revision.clone(),
            line_ending.encode(&text),
        );
        let sent = saved_documents::SentDocument::new(source, text, line_ending);
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    match ExtensionStore::for_user()?.call(&extension, action)? {
                        Response::Saved { revision } => Ok(revision),
                        _ => Err(ExtensionError::Provider(
                            tr!("extensions.extensions.expected_a_save_confirmation").into(),
                        )),
                    }
                })
                .await;
            // Also when this tab closed meanwhile: the extension has the new text.
            if let Ok(revision) = result.as_ref().cloned() {
                AsyncApp::update(cx, |cx| saved_documents::announce(sent, revision, cx));
            }
            let _ = this.update_in(cx, |ws, window, cx| {
                ws.finish_extension_save(doc_id, snapshot, line_ending, result, window, cx);
            });
        })
        .detach();
    }

    fn finish_extension_save(
        &mut self,
        doc_id: DocumentId,
        snapshot: creso_core::DocumentTextSnapshot,
        line_ending: LineEnding,
        result: Result<String, ExtensionError>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.saves.running.remove(&doc_id);
        let resave = self.saves.resave_needed.remove(&doc_id);
        let Some(source) = self.extensions.documents.get_mut(&doc_id) else {
            return;
        };
        let close_after = std::mem::take(&mut source.close_after_save);
        match result {
            Ok(revision) => source.revision = revision,
            Err(error) => {
                self.set_error(tr!("extensions.extensions.save_failed", error));
                cx.notify();
                return;
            }
        }
        self.sync_editor_to_document(doc_id, cx);
        let Some(doc) = self.tabs.document_mut(doc_id) else {
            return;
        };
        let encoding = doc.encoding();
        doc.mark_saved_snapshot(snapshot, line_ending, encoding);
        let dirty = doc.is_dirty();
        let name = doc.display_name();
        if close_after && !dirty {
            self.force_close_tab(doc_id, window, cx);
        } else if resave && dirty && (close_after || !self.saves.is_pending(doc_id)) {
            self.save_extension_document(doc_id, close_after, window, cx);
        } else {
            self.set_info(tr!("extensions.extensions.saved", name));
            self.update_window_title(window, cx);
            cx.notify();
        }
    }
}

// Video tabs: built-in viewers without a text buffer.
impl CresoWorkspace {
    /// Creates the video tab's view (nothing decodes until it is drawn).
    pub(in crate::workspace) fn attach_video_view(
        &mut self,
        doc_id: DocumentId,
        focus: bool,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(path) = self
            .tabs
            .document(doc_id)
            .and_then(|doc| doc.path().map(PathBuf::from))
        else {
            return;
        };
        let autoplay = self.config.autoplay_videos;
        let view = self.extensions.videos.ensure(doc_id, path, autoplay, cx);
        if focus {
            let handle = view.read(cx).focus_handle(cx);
            handle.focus(window, cx);
        }
    }

    /// The video tab's own view, reused between frames unless it changed.
    pub(crate) fn render_video_document(&self, doc_id: DocumentId) -> AnyElement {
        self.extensions.videos.view(doc_id).map_or_else(
            || gpui_kit::div().into_any_element(),
            |view| {
                view.clone()
                    .cached(StyleRefinement::default().size_full())
                    .into_any_element()
            },
        )
    }

    /// Focus a viewer without stealing focus from its page number, find or edit field.
    pub(super) fn focus_viewer(
        &self,
        doc_id: DocumentId,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        if let Some(view) = self.extensions.custom_editors.view(doc_id) {
            let view = view.read(cx);
            if !view.holds_focus(window, cx) {
                view.focus_handle(cx).focus(window, cx);
            }
            return true;
        }
        let Some(handle) = self.viewer_focus(doc_id, cx) else {
            return false;
        };
        if !handle.contains_focused(window, cx) {
            handle.focus(window, cx);
        }
        true
    }

    fn viewer_focus(&self, doc_id: DocumentId, cx: &App) -> Option<gpui_kit::FocusHandle> {
        self.extensions
            .videos
            .view(doc_id)
            .map(|view| view.read(cx).focus_handle(cx))
    }

    /// Drops the viewer state (image, video, custom editor) of a document that left every pane.
    pub(in crate::workspace) fn forget_viewers(&mut self, doc_id: DocumentId) {
        self.image_viewers.remove(&doc_id);
        self.extensions.videos.remove(doc_id);
        self.extensions.custom_editors.remove(doc_id);
    }

    /// The file of a video tab changed on disk: the tab starts over.
    pub(in crate::workspace) fn reload_video_from_disk(&self, doc_id: DocumentId, cx: &mut App) {
        if let Some(view) = self.extensions.videos.view(doc_id) {
            view.update(cx, super::video_view::VideoView::reload_from_disk);
        }
    }

    /// Turns starting videos at once on or off; tabs that already started keep playing or not.
    pub(crate) fn toggle_autoplay_videos(&mut self, cx: &mut Context<'_, Self>) {
        self.config.autoplay_videos = !self.config.autoplay_videos;
        self.extensions
            .videos
            .set_autoplay(self.config.autoplay_videos, cx);
        self.persist_config_async(cx);
        self.set_info(if self.config.autoplay_videos {
            tr!("extensions.extensions.autoplay_videos_on")
        } else {
            tr!("extensions.extensions.autoplay_videos_off")
        });
        cx.notify();
    }
}
