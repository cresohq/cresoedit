//! What a launch (`cresoedit <path>`) needs from a window. See [`crate::launch`].

use std::path::{Path, PathBuf};

use gpui_kit::{Context, Window};

use super::CresoWorkspace;

impl CresoWorkspace {
    /// The project folder of this window, also while it is still being opened.
    pub(crate) fn launch_project_root(&self) -> Option<PathBuf> {
        self.pending_project_path
            .clone()
            .or_else(|| self.explorer.root_path().map(Path::to_path_buf))
    }

    /// Opens `dir` as the project of this window. With `files`, these are its tabs and the last
    /// one is in front; without, the tabs of the project's last session come back.
    pub(crate) fn open_launch_project(
        &mut self,
        dir: &Path,
        files: Vec<PathBuf>,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        if files.is_empty() {
            self.open_project_async(dir, window, cx);
            return;
        }
        let active = files.last().cloned();
        self.open_project_with_restore_async(dir, files, active, window, cx);
    }
}
