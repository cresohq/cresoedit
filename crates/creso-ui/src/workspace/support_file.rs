//! Opening a file of the app itself (`config.toml`, the global `AGENTS.md`) in the editor.

use std::path::PathBuf;

use creso_kit::{Context, Window};

use super::CresoWorkspace;
use super::session::RestoredTabs;

/// Opens a file of the app itself as the active tab. `prepare` creates it when needed and
/// returns its path; it runs on the background executor.
pub(crate) fn open<E: std::fmt::Display + Send + 'static>(
    name: &'static str,
    opened: &'static str,
    prepare: impl FnOnce() -> Result<PathBuf, E> + Send + 'static,
    window: &Window,
    cx: &Context<'_, CresoWorkspace>,
) {
    cx.spawn_in(window, async move |this, cx| {
        let prepared = cx
            .background_executor()
            .spawn(async move { prepare() })
            .await;
        let _ = this.update_in(cx, |ws, window, cx| {
            match prepared {
                Ok(path) => {
                    ws.git.clear_active_diff();
                    // Opening it as the active tab leaves the fullscreen AI workspace (e.g.
                    // Creso Pilot) and focuses the editor; a failed load keeps the view and
                    // reports the error in the status bar.
                    let restore = RestoredTabs::plain(vec![path.clone()], Some(path));
                    ws.open_paths_with_active_async(restore, window, cx);
                    ws.set_info(opened);
                }
                Err(err) => ws.set_error(tr!("workspace.support_file.could_not_open", name, err)),
            }
            cx.notify();
        });
    })
    .detach();
}
