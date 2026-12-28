//! The workspace side of custom editor tabs: which extension opens a file, creating, drawing,
//! saving and reloading the tabs, and their events.

use std::path::{Path, PathBuf};

use creso_core::{Document, DocumentId};
use creso_kit::{
    AnyElement, App, Context, Focusable as _, IntoElement as _, ParentElement as _,
    StyleRefinement, Styled as _, Window,
};

use super::{CustomEditorEvent, EditorChoice, SaveTarget};
use crate::workspace::CresoWorkspace;

/// The editor that opens `path` by default, for local files only.
pub(crate) fn default_for(ws: &CresoWorkspace, path: &Path) -> Option<EditorChoice> {
    if creso_ssh::is_remote(path) {
        return None;
    }
    ws.extensions
        .custom_editors
        .default_for(path)
        .filter(|choice| !choice.text_buffer)
}

/// Editors that open `path` from a viewer's Edit button: they name its file extension and draw
/// it themselves. None for files on SSH hosts.
pub(crate) fn matching_editors(ws: &CresoWorkspace, path: &Path) -> Vec<EditorChoice> {
    if creso_ssh::is_remote(path) {
        return Vec::new();
    }
    ws.extensions.custom_editors.matching(path)
}

/// Sends the answer to a dialog that an editor extension showed for its document `handle` to
/// that document's tab, as [`creso_extensions::editors::Input::Answer`]. Gives the answer back
/// when no tab of this window holds the document (it was closed).
pub(crate) fn answer_dialog(
    ws: &CresoWorkspace,
    key: &creso_extensions::session::SessionKey,
    handle: creso_extension_api::session::Handle,
    answer: creso_extension_api::dialog::Answer,
    cx: &mut creso_kit::App,
) -> Result<(), creso_extension_api::dialog::Answer> {
    if !key.is_package() {
        return Err(answer);
    }
    let Some(view) = ws.extensions.custom_editors.views().find(|view| {
        let view = view.read(cx);
        view.extension_id() == key.extension_id
            && view
                .document
                .as_ref()
                .is_some_and(|document| document.handle() == handle)
    }) else {
        return Err(answer);
    };
    view.clone().update(cx, |view, cx| {
        view.send(creso_extensions::editors::Input::answer(answer), cx);
    });
    Ok(())
}

/// Runs `input` in the open tab of the extension `extension` that shows `path`, for a panel
/// of that extension. Another extension's tab is never touched.
///
/// # Errors
/// A message for the user when the extension has no such tab, or the tab has not loaded yet.
pub(crate) fn run_extension_input(
    ws: &CresoWorkspace,
    extension: &str,
    path: &Path,
    input: creso_extensions::editors::Input,
    cx: &mut creso_kit::App,
) -> Result<(), &'static str> {
    let view = ws
        .extensions
        .custom_editors
        .views()
        .find(|view| {
            let view = view.read(cx);
            view.extension_id() == extension && view.path() == path
        })
        .ok_or_else(|| tr!("extensions.custom_editor.no_open_tab_of_this_extension"))?;
    if !view.read(cx).is_loaded() {
        return Err(tr!("extensions.custom_editor.the_tab_is_still_loading"));
    }
    view.clone().update(cx, |view, cx| view.send(input, cx));
    Ok(())
}

/// Creates the tab's view (the file opens when it is first drawn). `false` when no editor
/// is available for it; the tab then shows nothing.
pub(crate) fn attach_view(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    focus: bool,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) -> bool {
    let Some(path) = ws
        .tabs
        .document(doc_id)
        .and_then(|doc| doc.path().map(PathBuf::from))
    else {
        return false;
    };
    let Some(view) = ws
        .extensions
        .custom_editors
        .ensure(doc_id, path, window, cx)
    else {
        return false;
    };
    if focus {
        let handle = view.read(cx).focus_handle(cx);
        handle.focus(window, cx);
    }
    true
}

/// The tab's own view, reused between frames unless it changed.
pub(crate) fn render_document(ws: &CresoWorkspace, doc_id: DocumentId, cx: &App) -> AnyElement {
    ws.extensions.custom_editors.view(doc_id).map_or_else(
        || {
            creso_kit::div()
                .p_4()
                .text_sm()
                .text_color(creso_kit::component::ActiveTheme::theme(cx).muted_foreground)
                .child(tr!(
                    "extensions.custom_editor.no_installed_extension_opens_this_file"
                ))
                .into_any_element()
        },
        |view| {
            view.clone()
                .cached(StyleRefinement::default().size_full())
                .into_any_element()
        },
    )
}

/// Opens `path` as a canvas tab of fake `pages` and focuses it (render-count harness).
#[cfg(test)]
pub(crate) fn open_fake_canvas_for_perf(
    ws: &mut CresoWorkspace,
    path: PathBuf,
    pages: Vec<creso_extensions::editors::PageSize>,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let Ok(doc) = Document::from_custom_file(DocumentId::new(0), path.clone()) else {
        return;
    };
    let doc_id = ws.register_doc_in_focused_pane(doc, false, false, window, cx);
    let view = ws
        .extensions
        .custom_editors
        .insert_fake_canvas_for_perf(doc_id, path, pages, window, cx);
    let handle = view.read(cx).focus_handle(cx);
    handle.focus(window, cx);
    cx.notify();
}

/// Tiles on screen in the focused canvas tab and how many had pixels (render-count harness).
#[cfg(test)]
pub(crate) fn canvas_tiles_for_perf(ws: &CresoWorkspace, cx: &App) -> (usize, usize) {
    ws.active_focused_doc_id()
        .and_then(|id| ws.extensions.custom_editors.view(id))
        .map_or((0, 0), |view| view.read(cx).canvas_tiles_for_perf())
}

/// Tiles the focused canvas tab requested since it opened (render-count harness).
#[cfg(test)]
pub(crate) fn canvas_tile_requests_for_perf(ws: &CresoWorkspace, cx: &App) -> usize {
    ws.active_focused_doc_id()
        .and_then(|id| ws.extensions.custom_editors.view(id))
        .map_or(0, |view| view.read(cx).canvas_tile_requests_for_perf())
}

/// The focused canvas tab, to feed it effects (render-count harness).
#[cfg(test)]
pub(crate) fn focused_canvas_for_perf(
    ws: &CresoWorkspace,
) -> Option<creso_kit::Entity<super::CustomEditorView>> {
    ws.active_focused_doc_id()
        .and_then(|id| ws.extensions.custom_editors.view(id))
        .cloned()
}

/// Saves a custom editor tab in place, unless another program changed the file.
pub(crate) fn save_in_place(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    close_after: bool,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let target = SaveTarget::InPlace;
    save(ws, doc_id, target, close_after, cx);
}

/// Whether the custom editor tab still has edits or a save queued or running.
pub(crate) fn is_busy(ws: &CresoWorkspace, doc_id: DocumentId, cx: &App) -> bool {
    ws.extensions
        .custom_editors
        .view(doc_id)
        .is_some_and(|view| {
            let view = view.read(cx);
            view.queue.running || view.queue.has_input()
        })
}

/// Saves a custom editor tab under `path` (Save As).
pub(crate) fn save_as(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    path: PathBuf,
    close_after: bool,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    save(ws, doc_id, SaveTarget::SaveAs(path), close_after, cx);
}

/// Saves a custom editor tab in place or under a new path.
fn save(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    target: SaveTarget,
    close_after: bool,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    if let Some(view) = ws.extensions.custom_editors.view(doc_id) {
        view.update(cx, |view, cx| view.save(target, close_after, cx));
    } else {
        ws.set_error(tr!(
            "extensions.custom_editor.no_installed_extension_can_save_this"
        ));
        cx.notify();
    }
}

/// The tab's file was renamed or moved in the Explorer: later saves write to `path`.
pub(crate) fn rebind(ws: &CresoWorkspace, doc_id: DocumentId, path: PathBuf, cx: &mut App) {
    if let Some(view) = ws.extensions.custom_editors.view(doc_id) {
        view.update(cx, |view, _| {
            // Unsaved edits stay; a tab that may only Save As keeps refusing to overwrite.
            if let Some(recovery) = &view.recovery {
                recovery.rebind(&path.to_string_lossy());
            }
            view.path = path;
        });
    }
}

/// The file changed on disk: a clean tab reads it again, a tab with edits keeps them.
pub(crate) fn reload_from_disk(ws: &CresoWorkspace, doc_id: DocumentId, cx: &mut App) {
    if let Some(view) = ws.extensions.custom_editors.view(doc_id) {
        view.update(cx, super::CustomEditorView::reload_from_disk);
    }
}

pub(super) fn on_event(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    event: CustomEditorEvent,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    match event {
        CustomEditorEvent::ApplyText => {
            if let Some(view) = ws.extensions.custom_editors.view(doc_id) {
                view.update(cx, |view, cx| view.apply_text(window, cx));
            }
        }
        CustomEditorEvent::ShowText => super::text_tabs::show_text(ws, doc_id, window, cx),
        CustomEditorEvent::SaveText(close) => ws.save_document_explicit(doc_id, close, window, cx),
        CustomEditorEvent::CloseTab(pane) => {
            ws.request_close_tab_in_pane(pane, doc_id, window, cx);
        }
        CustomEditorEvent::DirtyChanged(dirty) => {
            if let Some(doc) = ws.tabs.document_mut(doc_id) {
                doc.set_viewer_dirty(dirty);
            }
            if dirty {
                ws.pin_edited_preview(doc_id, cx);
            }
            ws.update_window_title(window, cx);
            cx.notify();
        }
        CustomEditorEvent::Saved {
            path,
            stamp,
            close_after,
        } => ws.finish_viewer_save(doc_id, &path, stamp, close_after, window, cx),
        CustomEditorEvent::SaveFailed(message) => {
            ws.set_error(tr!("extensions.custom_editor.save_failed", message));
            cx.notify();
        }
        CustomEditorEvent::Message(message) => {
            ws.set_info(message);
            cx.notify();
        }
    }
}

/// Opens `path` with `choice` as a new tab of the focused pane. A clean tab of the file is
/// replaced; one with unsaved edits stays and nothing opens.
pub(crate) fn open_with(
    ws: &mut CresoWorkspace,
    path: PathBuf,
    choice: EditorChoice,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    if creso_ssh::is_remote(&path) {
        ws.set_error(tr!(
            "extensions.custom_editor.files_on_ssh_hosts_cannot_open"
        ));
        cx.notify();
        return;
    }
    if let Some(open) = ws.tabs.document_id_for_path(&path) {
        if ws
            .extensions
            .custom_editors
            .view(open)
            .is_some_and(|view| view.read(cx).queue.running)
        {
            ws.set_info(tr!("extensions.shared.wait_for_the_current_edit_to"));
            cx.notify();
            return;
        }
        if choice.text_buffer && ws.tabs.document(open).is_some_and(Document::can_edit_text) {
            super::text_tabs::show_grid(ws, open, choice, window, cx);
            return;
        }
        ws.sync_editor_to_document(open, cx);
        let Some(doc) = ws.tabs.document(open) else {
            return;
        };
        if doc.is_dirty() {
            let name = doc.display_name();
            ws.set_error(tr!(
                "extensions.custom_editor.save_or_revert_the_changes_in",
                name
            ));
            cx.notify();
            return;
        }
        ws.force_close_tab(open, window, cx);
    }
    load_tab(path, choice, Load::OPEN, window, cx);
}

/// How [`load_tab`] places the tab.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Load {
    /// May open as a preview tab (when preview tabs are on).
    pub(crate) as_preview: bool,
    /// Moves the keyboard focus into the tab.
    pub(crate) focus: bool,
    /// The preview this load belongs to; a newer preview drops it.
    pub(crate) preview_request: Option<u64>,
}

impl Load {
    /// A tab the user asked for directly: permanent and focused.
    pub(crate) const OPEN: Self = Self {
        as_preview: false,
        focus: true,
        preview_request: None,
    };
}

/// Loads `path` as a custom editor tab of the focused pane (only its size is read here).
pub(crate) fn load_tab(
    path: PathBuf,
    choice: EditorChoice,
    load: Load,
    window: &Window,
    cx: &Context<'_, CresoWorkspace>,
) {
    let opening = path.clone();
    cx.spawn_in(window, async move |this, cx| {
        let loaded = cx
            .background_executor()
            .spawn(async move {
                if choice.text_buffer {
                    Document::from_file(DocumentId::new(0), path)
                } else {
                    Document::from_custom_file(DocumentId::new(0), path)
                }
            })
            .await;
        let _ = this.update_in(cx, |ws, window, cx| {
            if load
                .preview_request
                .is_some_and(|request| request != ws.preview_request)
            {
                // A newer preview replaced this one while it loaded.
                return;
            }
            match loaded {
                Ok(doc) => {
                    ws.extensions.custom_editors.set_pending(opening, choice);
                    let preview = load.as_preview && ws.config.preview_tabs;
                    ws.register_doc_in_focused_pane(doc, load.focus, preview, window, cx);
                    ws.update_window_title(window, cx);
                }
                Err(error) => ws.set_error(tr!("extensions.custom_editor.could_not_open", error)),
            }
            cx.notify();
        });
    })
    .detach();
}
