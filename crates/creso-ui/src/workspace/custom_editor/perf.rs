//! Access to settled editor state in the headless harness.
use super::CustomEditorView;
use crate::workspace::CresoWorkspace;
use gpui_kit::Entity;
pub(crate) fn refresh(ws: &mut CresoWorkspace, cx: &gpui_kit::Context<'_, CresoWorkspace>) {
    crate::workspace::extensions::ExtensionSidebar::perf_refresh(ws, cx);
}
impl crate::workspace::extensions::ExtensionSidebar {
    pub(crate) fn perf_grid(&self) -> Option<Entity<CustomEditorView>> {
        self.custom_editors.views().next().cloned()
    }
    pub(crate) fn perf_editors(&self) -> (bool, usize) {
        let tabs = &self.custom_editors;
        (tabs.any(), tabs.registry().running())
    }
    pub(crate) fn stop_perf_editors(&self) {
        self.custom_editors
            .registry()
            .stop_extension("creso.tables");
    }
}
impl CustomEditorView {
    /// Whether the rows from `top` on arrived and no input is waiting for its answer. Unlike
    /// [`Self::settled`], this also holds for editors without a text buffer.
    #[cfg(not(target_os = "linux"))]
    pub(crate) fn rows_ready(&self, top: u64) -> bool {
        self.top == top
            && self.cache.current(top)
            && self.cache.current(top + super::model::PAGE)
            && !self.queue.running
    }
    /// Counts every change of the content; rises with each edit the extension answered.
    #[cfg(not(target_os = "linux"))]
    pub(crate) const fn content_revision(&self) -> u64 {
        self.cache.revision()
    }
    #[cfg(not(target_os = "linux"))]
    pub(crate) fn perf_path(&self) -> std::path::PathBuf {
        self.path.clone()
    }
    #[cfg(not(target_os = "linux"))]
    pub(crate) const fn first_row(&self) -> u64 {
        self.top
    }
    pub(crate) fn cell_ready(&self) -> bool {
        self.prompt.as_ref().is_some_and(|p| !p.loading)
    }
    pub(crate) const fn position(&self) -> (u64, u16, usize) {
        (
            self.selection.cursor.row,
            self.selection.cursor.column,
            self.columns.start,
        )
    }
    pub(crate) fn settled(&self, top: u64, revision: u64) -> bool {
        self.top == top
            && self.cache.current(top)
            && self.cache.current(top + 64)
            && !self.queue.running
            && self
                .text
                .as_ref()
                .is_some_and(|text| text.revision >= revision)
    }
}
