//! Tabs whose content an extension draws through `ui.editors`: the host shows a virtual grid,
//! edits and undo belong to the extension or to the tab's normal text buffer.
//!
//! Free when unused: without an enabled extension that declares editors, nothing here runs and
//! files open as before. A session starts with the first open tab of an extension and ends with
//! its last one.

mod actions;
pub(crate) mod binary;
mod canvas;
mod geometry;
pub(crate) mod images;
mod input;
mod keys;
pub(crate) mod menu;
mod model;
#[cfg(test)]
pub(crate) mod perf;
mod prompt;
mod queue;
mod render;
mod text;
pub(crate) mod text_tabs;
mod view;
pub(crate) mod workspace;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use creso_core::DocumentId;
use creso_extensions::editors::ExtensionEditors;
use creso_extensions::session::SessionRegistry;
use gpui_kit::{App, AppContext as _, Context, Entity, Subscription, Window};

pub(crate) use actions::{
    CUSTOM_EDITOR_CONTEXT, GridCopy, GridCut, GridEscape, GridGoTo, GridPaste, GridRedo,
    GridSelectAll, GridShiftTab, GridTab, GridUndo,
};
pub(crate) use queue::SaveTarget;
pub(crate) use view::{CustomEditorEvent, CustomEditorView};

use crate::workspace::CresoWorkspace;

/// One editor of one extension, as offered for a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EditorChoice {
    pub(crate) extension: String,
    pub(crate) editor: String,
    /// Menu label, for example “Hex Editor (Hex Editor)”.
    pub(crate) title: String,
    pub(crate) text_buffer: bool,
}

/// An extension's editors with its display name and installed version.
struct Provider {
    name: String,
    version: String,
    editors: Arc<ExtensionEditors>,
}

/// An extension that offers editors, as the inventory lists it.
pub(crate) struct OfferedEditors {
    pub(crate) name: String,
    pub(crate) version: String,
    pub(crate) editors: Arc<ExtensionEditors>,
}

/// Every custom editor tab of a workspace window and the editors installed extensions offer.
#[derive(Default)]
pub(crate) struct CustomEditorTabs {
    registry: Arc<SessionRegistry>,
    providers: Vec<Provider>,
    views: HashMap<DocumentId, (Entity<CustomEditorView>, Subscription)>,
    /// Editor picked for a file that is opening, by path; taken when its tab is created.
    pending: HashMap<PathBuf, EditorChoice>,
    /// A text view keeps only its way back to the grid. No session or edit listener.
    text_mode: HashMap<DocumentId, (EditorChoice, Option<text::SavedView>)>,
    /// Binary files opened before the extension inventory loaded (a restored session); they
    /// open once it has (see [`binary::open_awaiting_inventory`]).
    awaiting_inventory: Vec<(PathBuf, workspace::Load)>,
    /// Files whose extension is installed but must be updated first (PDF Viewer 1.x). They stay
    /// in the session and open once an editor for them is installed.
    awaiting_editor: Vec<(PathBuf, workspace::Load)>,
}

impl CustomEditorTabs {
    pub(crate) fn view(&self, doc_id: DocumentId) -> Option<&Entity<CustomEditorView>> {
        self.views.get(&doc_id).map(|(view, _)| view)
    }

    /// Every custom editor tab of the window.
    pub(crate) fn views(&self) -> impl Iterator<Item = &Entity<CustomEditorView>> {
        self.views.values().map(|(view, _)| view)
    }

    /// Whether any extension offers an editor.
    pub(crate) const fn any(&self) -> bool {
        !self.providers.is_empty()
    }

    /// Replaces the offered editors. Sessions of extensions that are gone or were updated stop,
    /// and so do their tabs; extensions without open tabs forget earlier failures.
    pub(crate) fn set_providers(&mut self, offered: Vec<OfferedEditors>, cx: &mut App) {
        let previous = std::mem::take(&mut self.providers);
        self.providers = offered
            .into_iter()
            .map(|offer| Provider {
                name: offer.name,
                version: offer.version,
                editors: offer.editors,
            })
            .collect();
        let open: std::collections::HashSet<String> = self
            .views
            .values()
            .map(|(view, _)| view.read(cx).extension_id().to_owned())
            .collect();
        for old in &previous {
            let id = old.editors.extension_id();
            let current = self
                .providers
                .iter()
                .find(|provider| provider.editors.extension_id() == id);
            let reason = match current {
                None => "The extension for this tab was turned off or removed.",
                Some(provider) if provider.version != old.version => {
                    "The extension for this tab was updated."
                }
                Some(_) => {
                    if !open.contains(id) {
                        // Nothing open: clears a failed start or crash so the next tab retries.
                        self.registry.stop_extension(id);
                    }
                    continue;
                }
            };
            self.registry.stop_extension(id);
            for (view, _) in self.views.values() {
                if view.read(cx).extension_id() == id {
                    view.update(cx, |view, cx| {
                        view.available = false;
                        view.request_stop(reason, cx);
                    });
                }
            }
        }
        // A stopped tab keeps its original editor id and pending edits, never a fallback
        // editor. Only a matching contribution can offer a user-initiated retry.
        for (view, _) in self.views.values() {
            let tab = view.read(cx);
            if !tab.available
                && let Some(provider) = self.providers.iter().find(|provider| {
                    provider.editors.extension_id() == tab.extension_id()
                        && provider.editors.editors().iter().any(|entry| {
                            entry.id == tab.editor && entry.text_buffer == tab.text.is_some()
                        })
                })
            {
                view.update(cx, |tab, cx| {
                    tab.editors = Arc::clone(&provider.editors);
                    tab.available = true;
                    cx.notify();
                });
            }
        }
    }

    /// The window's shared session registry for editor sessions.
    pub(crate) fn registry(&self) -> Arc<SessionRegistry> {
        Arc::clone(&self.registry)
    }

    /// Editors that open `path` by default, first match first.
    pub(crate) fn default_for(&self, path: &Path) -> Option<EditorChoice> {
        let name = path.file_name()?.to_string_lossy();
        self.choices(|editor| editor.default && editor.matches(&name))
            .into_iter()
            .next()
    }

    /// The first editor that shows files that look binary.
    pub(crate) fn binary_fallback(&self) -> Option<EditorChoice> {
        self.choices(|editor| editor.binary).into_iter().next()
    }

    /// Every editor for `path` (Open With): matching ones first, then binary viewers.
    pub(crate) fn offered_for(&self, path: &Path) -> Vec<EditorChoice> {
        let name = path
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
        let mut choices = self.choices(|editor| editor.matches(&name));
        for choice in self.choices(|editor| editor.binary) {
            if !choices.contains(&choice) {
                choices.push(choice);
            }
        }
        choices
    }

    /// Editors that name `path`'s file extension and draw it themselves (no text-buffer grids),
    /// for an Edit button in a viewer of that file.
    pub(crate) fn matching(&self, path: &Path) -> Vec<EditorChoice> {
        let Some(name) = path.file_name().map(|name| name.to_string_lossy()) else {
            return Vec::new();
        };
        self.choices(|editor| !editor.text_buffer && editor.matches(&name))
    }

    fn choices(
        &self,
        wanted: impl Fn(&creso_extensions::editors::EditorContribution) -> bool,
    ) -> Vec<EditorChoice> {
        self.providers
            .iter()
            .flat_map(|provider| {
                provider
                    .editors
                    .editors()
                    .iter()
                    .filter(|editor| wanted(editor))
                    .map(|editor| EditorChoice {
                        extension: provider.editors.extension_id().to_owned(),
                        editor: editor.id.clone(),
                        text_buffer: editor.text_buffer,
                        title: if editor.title == provider.name {
                            editor.title.clone()
                        } else {
                            format!("{} ({})", editor.title, provider.name)
                        },
                    })
            })
            .collect()
    }

    /// Remembers which editor opens `path` once its tab exists.
    pub(crate) fn set_pending(&mut self, path: PathBuf, choice: EditorChoice) {
        self.pending.insert(path, choice);
    }

    /// The tab's view, created on first use. Creating it starts nothing; the file opens when
    /// the tab is first drawn.
    pub(crate) fn ensure(
        &mut self,
        doc_id: DocumentId,
        path: PathBuf,
        window: &Window,
        cx: &mut Context<'_, CresoWorkspace>,
    ) -> Option<Entity<CustomEditorView>> {
        if let Some((view, _)) = self.views.get(&doc_id) {
            return Some(view.clone());
        }
        let choice = self
            .pending
            .remove(&path)
            .or_else(|| self.default_for(&path))?;
        self.create(doc_id, path, choice, None, window, cx)
    }

    fn create(
        &mut self,
        doc_id: DocumentId,
        path: PathBuf,
        choice: EditorChoice,
        buffer: Option<Entity<gpui_kit::component::input::EditorState>>,
        window: &Window,
        cx: &mut Context<'_, CresoWorkspace>,
    ) -> Option<Entity<CustomEditorView>> {
        if choice.text_buffer != buffer.is_some() {
            return None;
        }
        let editors = self
            .providers
            .iter()
            .find(|provider| provider.editors.extension_id() == choice.extension)
            .map(|provider| Arc::clone(&provider.editors))?;
        let view = cx.new(|cx| {
            let mut view = CustomEditorView::new(doc_id, path, editors, choice.editor.clone(), cx);
            if let Some(editor) = buffer {
                view.bind_text(editor, choice, cx);
            }
            view
        });
        let subscription = cx.subscribe_in(
            &view,
            window,
            move |workspace, _, event: &CustomEditorEvent, window, cx| {
                workspace::on_event(workspace, doc_id, event.clone(), window, cx);
            },
        );
        self.views.insert(doc_id, (view.clone(), subscription));
        Some(view)
    }

    /// A canvas tab of fake `pages` for `doc_id`, without an extension (render-count harness).
    #[cfg(test)]
    pub(crate) fn insert_fake_canvas_for_perf(
        &mut self,
        doc_id: DocumentId,
        path: PathBuf,
        pages: Vec<creso_extensions::editors::PageSize>,
        window: &Window,
        cx: &mut Context<'_, CresoWorkspace>,
    ) -> Entity<CustomEditorView> {
        let program = creso_extensions::session::SessionProgram::from_binary(Vec::new());
        let editors = Arc::new(ExtensionEditors::new(
            0,
            "perf.canvas",
            program,
            &[],
            Arc::clone(&self.registry),
        ));
        let view = cx.new(|cx| {
            let mut view = CustomEditorView::new(doc_id, path, editors, "canvas".into(), cx);
            view.open_fake_canvas_for_perf(pages, Arc::new(canvas::FakeTiles), cx);
            view
        });
        let subscription = cx.subscribe_in(&view, window, |_, _, _: &CustomEditorEvent, _, _| {});
        self.views.insert(doc_id, (view.clone(), subscription));
        view
    }

    /// Forgets a tab; its handle is released and the session ends with the last tab.
    pub(crate) fn remove(&mut self, doc_id: DocumentId) {
        self.views.remove(&doc_id);
        self.text_mode.remove(&doc_id);
    }

    pub(crate) fn clear(&mut self) {
        self.views.clear();
        self.text_mode.clear();
        self.pending.clear();
        self.awaiting_editor.clear();
    }

    /// Files that wait for an updated extension; the session keeps them open.
    pub(crate) fn awaiting_editor_paths(&self) -> impl Iterator<Item = &Path> {
        self.awaiting_editor.iter().map(|(path, _)| path.as_path())
    }
}
