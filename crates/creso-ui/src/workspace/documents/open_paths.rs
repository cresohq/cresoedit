//! Opens files from disk as tabs of the focused pane, together with the unsaved tabs backed up
//! for the project that opens.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use creso_core::{CoreError, Document, DocumentId, RestoredBuffer, RestoredDocument};
use creso_kit::{Context, Window};
use tracing::error;

use crate::launch::new_files;
use crate::unsaved_backups::{Adopted, UnsavedBackups};
use crate::workspace::CresoWorkspace;
use crate::workspace::custom_editor::binary::open_binary_file;
use crate::workspace::custom_editor::workspace::{self as custom_editor, Load};
use crate::workspace::project_focus::still_wanted;
use crate::workspace::session::{RestoredTabs, editor_state};

/// A tab to open: a file from disk, or an unsaved buffer from a backup.
struct OpenItem {
    /// The file, or `None` for an untitled tab.
    path: Option<PathBuf>,
    result: Result<Document, CoreError>,
    /// For a buffer from a backup: whether its file changed on disk since.
    restored: Option<bool>,
}

/// Puts the `restored` buffers into the `loaded` files: a backup of a file that opens anyway
/// replaces its disk version in place; other unsaved buffers open after the files. Buffers
/// that turned out equal to their file are dropped unless the file opens anyway.
fn merge_restored(
    loaded: Vec<(PathBuf, Result<Document, CoreError>)>,
    restored: Vec<RestoredDocument>,
) -> Vec<OpenItem> {
    let mut items: Vec<OpenItem> = loaded
        .into_iter()
        .map(|(path, result)| OpenItem {
            path: Some(path),
            result,
            restored: None,
        })
        .collect();
    for buffer in restored {
        let path = buffer.document.path().map(PathBuf::from);
        let open = path.as_ref().and_then(|path| {
            items
                .iter_mut()
                .find(|item| item.path.as_ref() == Some(path))
        });
        if let Some(item) = open {
            item.result = Ok(buffer.document);
            item.restored = Some(buffer.changed_on_disk);
        } else if buffer.document.is_dirty() {
            items.push(OpenItem {
                path,
                result: Ok(buffer.document),
                restored: Some(buffer.changed_on_disk),
            });
        }
    }
    items
}

/// Loads the `paths` and the backed-up `buffers`. Blocking: background executor only.
fn load_items(
    paths: Vec<PathBuf>,
    new: &HashSet<PathBuf>,
    buffers: Vec<RestoredBuffer>,
) -> Vec<OpenItem> {
    let loaded = paths
        .into_iter()
        .map(|path| {
            let res = new_files::load(path.clone(), new);
            (path, res)
        })
        .collect();
    let restored = buffers
        .into_iter()
        .map(|buffer| buffer.into_document(DocumentId::new(0)))
        .collect();
    merge_restored(loaded, restored)
}

/// Status message after unsaved tabs came back, or `None` when none did.
fn restored_message(restored: usize, changed_on_disk: usize) -> Option<String> {
    let tabs = match restored {
        0 => return None,
        1 => String::from(tr!("workspace.open_paths.restored_1_unsaved_tab")),
        count => tr!("workspace.open_paths.restored_unsaved_tabs", count),
    };
    Some(match changed_on_disk {
        0 => tabs,
        1 => tr!("workspace.open_paths.n_1_file_changed_on_disk_use", tabs),
        count => tr!(
            "workspace.open_paths.files_changed_on_disk_use_save",
            tabs,
            count
        ),
    })
}

/// What [`open_paths`] opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::workspace) enum OpenKind {
    /// Tabs the user or a launch asked for.
    Tabs,
    /// The saved tabs of a window or project. When there are any, the agent prompt keeps the
    /// focus if it shows; afterwards, the launch files that waited for them open.
    Session,
}

/// Opens the `restore` files as tabs of the focused pane; its active file comes to the front. A
/// saved split layout puts them back into their panes, and saved positions move each editor's
/// caret and scroll. A file that a launch asked for but that does not exist yet opens as an
/// empty tab (see [`new_files`]). With `unsaved`, the backed-up unsaved tabs open too.
/// `window_project` is what the window shows now.
pub(in crate::workspace) fn open_paths(
    restore: RestoredTabs,
    kind: OpenKind,
    unsaved: Option<async_channel::Receiver<Adopted>>,
    window_project: Option<PathBuf>,
    window: &Window,
    cx: &Context<'_, CresoWorkspace>,
) {
    let RestoredTabs {
        files: paths,
        active: active_file,
        editor,
    } = restore;
    let backups_only = paths.is_empty() && unsaved.is_some();
    let restore_agent_focus = kind == OpenKind::Session && !paths.is_empty();
    let releaser = unsaved.as_ref().and_then(|_| UnsavedBackups::releaser(cx));
    let new = new_files::among(&paths, cx);
    // Without a project, its tabs move into the one that opens meanwhile.
    let loads_for = window_project;
    cx.spawn_in(window, async move |this, cx| {
        let adopted = match unsaved {
            Some(answer) => answer.recv().await.unwrap_or_default(),
            None => Adopted::default(),
        };
        let Adopted { slots, buffers } = adopted;
        let (items, new) = cx
            .background_executor()
            .spawn(async move { (load_items(paths, &new, buffers), new) })
            .await;
        if backups_only && items.is_empty() && slots.is_empty() {
            if kind == OpenKind::Session {
                let _ = this.update_in(cx, |ws, window, cx| ws.finish_session_restore(window, cx));
            }
            return;
        }

        let adopted_slots = slots.clone();
        let opened = this.update_in(cx, |ws, window, cx| {
            if !still_wanted(loads_for.as_deref(), ws.shown_project()) {
                // The window shows another project by now, and the files belong to this one.
                new_files::forget(&new, cx);
                return false;
            }
            if kind == OpenKind::Session {
                // They open now, each of them or none.
                ws.pending_restore.tabs.clear();
            }
            let mut opened_tab = false;
            let mut active_doc_id = None;
            let (mut restored, mut changed_on_disk) = (0, 0);
            for item in items {
                match item.result {
                    Ok(doc) => {
                        let is_target_active = active_file
                            .as_deref()
                            .is_some_and(|target| item.path.as_deref() == Some(target));
                        let id = match item.restored {
                            Some(changed) => {
                                let placed = place_restored(ws, doc, window, cx);
                                if let Some(id) = placed.filter(|_| changed) {
                                    ws.git.worktree.stale_docs.mark_restored(id);
                                    changed_on_disk += 1;
                                }
                                restored += usize::from(placed.is_some());
                                placed.or_else(|| {
                                    let path = item.path.as_deref()?;
                                    ws.tabs.document_id_for_path(path)
                                })
                            }
                            None => place_launch_file(ws, doc, window, cx),
                        };
                        opened_tab |= id.is_some();
                        if is_target_active {
                            active_doc_id = id;
                        }
                    }
                    Err(err) => {
                        open_other_or_report(ws, &item.path.unwrap_or_default(), &err, window, cx);
                    }
                }
            }
            ws.adopt_unsaved_slots(slots, cx);
            if let Some(message) = restored_message(restored, changed_on_disk) {
                ws.set_routine_info(message);
            }
            new_files::forget(&new, cx);
            restore_layout(ws, &editor, active_doc_id, kind, opened_tab, window, cx);
            if restore_agent_focus {
                ws.focus_chat_prompt_if_visible(window, cx);
            }
            ws.update_window_title(window, cx);
            if kind == OpenKind::Session {
                ws.finish_session_restore(window, cx);
            }
            cx.notify();
            true
        });
        if !matches!(opened, Ok(true))
            && let Some(releaser) = releaser
        {
            // The window closed or left the project first: the backups wait for the next window of the project.
            releaser.release(adopted_slots);
        }
    })
    .detach();
}

/// Opens a file that is no text in the viewer for it, or says why it could not be opened.
fn open_other_or_report(
    ws: &mut CresoWorkspace,
    path: &Path,
    err: &CoreError,
    window: &Window,
    cx: &Context<'_, CresoWorkspace>,
) {
    if open_binary_file(ws, path, err, Load::OPEN, window, cx) {
        return;
    }
    error!(?path, ?err, "Failed to load file");
    ws.set_error(tr!(
        "workspace.open_paths.could_not_open",
        path = path.display(),
        err
    ));
}

/// Restoring a saved tab should not pull the user out of Chat. Opening a file should.
fn restore_layout(
    ws: &mut CresoWorkspace,
    editor: &creso_core::EditorSession,
    active_doc_id: Option<DocumentId>,
    kind: OpenKind,
    opened_tab: bool,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let keep_chat = ws.agent_fullscreen_open;
    editor_state::apply_file_views(ws, editor, cx);
    if !editor_state::restore_split_layout(ws, editor, window, cx)
        && let Some(doc_id) = active_doc_id
    {
        ws.activate_open_tab(doc_id, window, cx);
    }
    ws.modal.pending_close = None;
    if !editor.is_empty() {
        // The tabs above were saved one by one before their panes and positions came back.
        ws.save_active_project_session(cx);
    }
    if kind == OpenKind::Session {
        ws.restore_previews(window, cx);
    }
    if kind == OpenKind::Session && keep_chat {
        ws.agent_fullscreen_open = true;
        if ws.modal.active.is_none() {
            ws.focus_handle.focus(window, cx);
        }
    } else if kind == OpenKind::Tabs && opened_tab {
        ws.agent_fullscreen_open = false;
    }
}

/// Opens a launch file as a tab of the focused pane and returns it. A file with a default
/// extension editor opens in that editor's tab instead, which loads on its own (`None`).
fn place_launch_file(
    ws: &mut CresoWorkspace,
    doc: Document,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) -> Option<DocumentId> {
    let custom = doc.path().and_then(|path| {
        custom_editor::default_for(ws, path).map(|choice| (path.to_path_buf(), choice))
    });
    if let Some((path, choice)) = custom {
        custom_editor::load_tab(path, choice, Load::OPEN, window, cx);
        return None;
    }
    Some(ws.register_doc_in_focused_pane(doc, true, false, window, cx))
}

/// Opens a buffer from a backup as a tab and returns it. A backup of a file that is already
/// open replaces the tab's text when the tab has no edits of its own; a tab with edits keeps
/// them (they are newer) and `None` is returned.
fn place_restored(
    ws: &mut CresoWorkspace,
    doc: Document,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) -> Option<DocumentId> {
    let path = doc.path().map(PathBuf::from);
    let open = path
        .as_deref()
        .and_then(|path| ws.tabs.document_id_for_path(path));
    let id = match (open, path) {
        (Some(open), Some(path)) => {
            let clean = ws.tabs.document(open).is_some_and(|tab| !tab.is_dirty());
            if !clean || !doc.is_dirty() {
                return None;
            }
            ws.reload_worktree_document(open, &path, Ok(doc), window, cx);
            open
        }
        _ => ws.register_doc_in_focused_pane(doc, true, false, window, cx),
    };
    ws.note_unsaved_change(id, cx);
    Some(id)
}

#[cfg(test)]
mod tests;
