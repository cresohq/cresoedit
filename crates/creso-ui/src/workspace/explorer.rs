//! Schedules Explorer directory reads and keeps the row snapshot used for rendering and navigation.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use creso_projects::{ExplorerChanges, ExplorerRows, FlatTreeRow, read_explorer_directory};
use gpui_kit::{Context, ScrollStrategy, Task};

use super::CresoWorkspace;

#[derive(Default)]
pub(crate) struct ExplorerState {
    outline: ExplorerRows,
    dirty: HashSet<PathBuf>,
    loading: HashSet<PathBuf>,
    task: Option<Task<()>>,
    reveal: Option<PathBuf>,
}

impl ExplorerState {
    pub(crate) fn rows(&self) -> &[FlatTreeRow] {
        &self.outline.rows
    }

    pub(super) fn scroll_to_path(&self, path: &Path) -> Option<usize> {
        self.rows().iter().position(|row| {
            row.path == path || row.segments.iter().any(|segment| segment.path == path)
        })
    }
}

impl CresoWorkspace {
    pub(super) fn refresh_explorer(
        &mut self,
        changes: Option<&ExplorerChanges>,
        cx: &Context<'_, Self>,
    ) {
        let Some(tree) = &mut self.project_tree else {
            return;
        };
        let respect_gitignore = self.config.explorer_respect_gitignore;
        let affected = |path: &Path| {
            changes.is_none_or(|changes| changes.affects_directory(path, respect_gitignore))
        };
        let open: HashSet<&Path> = self
            .explorer
            .outline
            .open_directories
            .iter()
            .map(PathBuf::as_path)
            .collect();

        let removed = tree.retain_listings(|path| open.contains(path) || !affected(path));
        self.explorer.dirty.extend(
            open.into_iter()
                .chain(self.explorer.loading.iter().map(PathBuf::as_path))
                .filter(|path| affected(path))
                .map(Path::to_path_buf),
        );
        if removed {
            self.update_explorer(cx);
        } else if !self.explorer.dirty.is_empty() {
            self.load_explorer_directories(cx);
        }
    }

    /// Keeps arrow-key selection in view without jumping (edge-aligned when needed).
    pub(super) fn scroll_explorer_to_row(&mut self, index: usize) {
        self.scroll_explorer_with(index, ScrollStrategy::Nearest);
    }

    /// Centers a revealed file when it is off-screen; no-ops when already fully visible.
    pub(super) fn reveal_explorer_row(&mut self, index: usize) {
        self.scroll_explorer_with(index, ScrollStrategy::Center);
    }

    fn scroll_explorer_with(&mut self, index: usize, strategy: ScrollStrategy) {
        self.explorer.reveal = None;
        self.sidebar_scroll.scroll_to_item(index, strategy);
    }

    pub(super) fn scroll_explorer_to_prompt(&mut self, index: usize) {
        self.explorer.reveal = None;
        let mut scroll = self.sidebar_scroll.0.borrow_mut();
        scroll.deferred_scroll_to_item = None;
        scroll.base_handle.scroll_to_item(index);
    }

    pub(super) fn reveal_explorer_path(&mut self, path: PathBuf, cx: &Context<'_, Self>) {
        self.explorer.reveal = Some(path);
        self.update_explorer(cx);
    }

    pub(super) fn retry_explorer_directory(&mut self, dir: &Path) {
        if self
            .project_tree
            .as_ref()
            .is_some_and(|tree| tree.listing_error(dir).is_some())
        {
            self.explorer.dirty.insert(dir.to_path_buf());
        }
    }

    pub(super) fn update_explorer(&mut self, cx: &Context<'_, Self>) {
        let Some(tree) = &self.project_tree else {
            return;
        };
        self.explorer.outline = tree.visible_rows(&self.expanded_dirs);
        self.load_explorer_directories(cx);
    }

    fn load_explorer_directories(&mut self, cx: &Context<'_, Self>) {
        let Some(tree) = &self.project_tree else {
            return;
        };
        let requested: Vec<_> = self
            .explorer
            .outline
            .open_directories
            .iter()
            .filter(|dir| self.explorer.dirty.contains(*dir) || !tree.has_listing(dir))
            .cloned()
            .collect();

        if let Some(path) = &self.explorer.reveal {
            if let Some(index) = self.explorer.scroll_to_path(path) {
                self.reveal_explorer_row(index);
            } else if requested.is_empty() && self.explorer.loading.is_empty() {
                self.explorer.reveal = None;
            }
        }
        if requested.is_empty() || self.explorer.task.is_some() {
            return;
        }

        for dir in &requested {
            self.explorer.dirty.remove(dir);
        }
        self.explorer.loading = requested.iter().cloned().collect();
        let respect_gitignore = self.config.explorer_respect_gitignore;
        self.explorer.task = Some(cx.spawn(async move |this, cx| {
            let listings = cx
                .background_executor()
                .spawn(async move {
                    requested
                        .into_iter()
                        .map(|dir| {
                            let listing = read_explorer_directory(&dir, respect_gitignore);
                            (dir, listing)
                        })
                        .collect::<Vec<_>>()
                })
                .await;

            let _ = this.update(cx, |ws, cx| {
                ws.explorer.task.take();
                ws.explorer.loading.clear();
                if let Some(tree) = &mut ws.project_tree {
                    for (dir, listing) in listings {
                        if !ws.explorer.dirty.contains(&dir) {
                            tree.set_listing(dir, listing);
                        }
                    }
                }
                ws.update_explorer(cx);
                cx.notify();
            });
        }));
    }
}
