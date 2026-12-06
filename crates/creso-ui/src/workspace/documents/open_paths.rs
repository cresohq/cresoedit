//! Opens files from disk as tabs of the focused pane.

use std::path::PathBuf;

use gpui_kit::{Context, Window};
use tracing::error;

use crate::launch::new_files;
use crate::workspace::CresoWorkspace;

/// Opens `paths` as tabs of the focused pane; `active_file` comes to the front. A file that a
/// launch asked for but that does not exist yet opens as an empty tab (see [`new_files`]).
pub(super) fn open_paths(
    paths: Vec<PathBuf>,
    active_file: Option<PathBuf>,
    restore_agent_focus: bool,
    window: &Window,
    cx: &Context<'_, CresoWorkspace>,
) {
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
            if let Some(doc_id) = active_doc_id {
                ws.activate_open_tab(doc_id, window, cx);
            }
            ws.pending_restore_files.clear();
            ws.pending_restore_active = None;
            ws.modal.pending_close = None;
            if restore_agent_focus {
                ws.focus_agent_prompt_if_visible(window, cx);
            }
            ws.update_window_title(window, cx);
            cx.notify();
        });
    })
    .detach();
}
