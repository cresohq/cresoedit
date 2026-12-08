//! Opens files from disk as tabs of the focused pane.

use gpui_kit::{Context, Window};
use tracing::error;

use crate::launch::new_files;
use crate::workspace::CresoWorkspace;
use crate::workspace::session::{RestoredTabs, editor_state};

/// Opens the `restore` files as tabs of the focused pane; its active file comes to the front. A
/// saved split layout puts them back into their panes, and saved positions move each editor's
/// caret and scroll. A file that a launch asked for but that does not exist yet opens as an
/// empty tab (see [`new_files`]).
pub(super) fn open_paths(
    restore: RestoredTabs,
    restore_agent_focus: bool,
    window: &Window,
    cx: &Context<'_, CresoWorkspace>,
) {
    let RestoredTabs {
        files: paths,
        active: active_file,
        editor,
    } = restore;
    let new = new_files::among(&paths, cx);
    cx.spawn_in(window, async move |this, cx| {
        let (loaded_docs, new) = cx
            .background_executor()
            .spawn(async move {
                let loaded = paths
                    .into_iter()
                    .map(|path| {
                        let res = new_files::load(path.clone(), &new);
                        (path, res)
                    })
                    .collect::<Vec<_>>();
                (loaded, new)
            })
            .await;

        let _ = this.update_in(cx, |ws, window, cx| {
            let mut active_doc_id = None;
            for (path, result) in loaded_docs {
                match result {
                    Ok(doc) => {
                        let is_target_active = active_file
                            .as_deref()
                            .is_some_and(|target| target == path.as_path());
                        let id = ws.register_doc_in_focused_pane(doc, true, false, window, cx);
                        if is_target_active {
                            active_doc_id = Some(id);
                        }
                    }
                    Err(err) => {
                        error!(?path, ?err, "Failed to load file");
                        ws.set_error(format!("Could not open {}: {err}", path.display()));
                    }
                }
            }
            new_files::forget(&new, cx);
            editor_state::apply_file_views(ws, &editor, cx);
            if !editor_state::restore_split_layout(ws, &editor, window, cx)
                && let Some(doc_id) = active_doc_id
            {
                ws.activate_open_tab(doc_id, window, cx);
            }
            ws.pending_restore.clear();
            ws.modal.pending_close = None;
            if !editor.is_empty() {
                // The tabs above were saved one by one before their panes and positions came back.
                ws.save_active_project_session(cx);
            }
            if restore_agent_focus {
                ws.focus_agent_prompt_if_visible(window, cx);
            }
            ws.update_window_title(window, cx);
            cx.notify();
        });
    })
    .detach();
}
