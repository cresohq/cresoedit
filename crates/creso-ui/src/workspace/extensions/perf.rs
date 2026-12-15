//! Process bookkeeping for the render-count scenarios.
use super::ExtensionSidebar;

impl ExtensionSidebar {
    /// Extension processes of this window that still run, in every registry of the window.
    pub(crate) fn perf_running(&self) -> usize {
        self.custom_editors.registry().running()
            + self.views.registry().running()
            + self.language_tools.registry().running()
            + self.targets.running()
    }

    /// Stops every session of the extensions `ids` and the status views, in all windows.
    pub(crate) fn stop_perf_extensions(&mut self, ids: &[&str]) {
        self.stop_perf_views();
        for id in ids {
            self.custom_editors.registry().stop_extension(id);
            self.language_tools.registry().stop_extension(id);
            self.targets.stop_extension(id);
        }
    }
}
