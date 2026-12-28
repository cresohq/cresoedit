//! Schedules Explorer directory reads and keeps the row snapshot used for rendering and navigation.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use creso_kit::{Context, ScrollStrategy, Task, Window, point, px};
use creso_projects::{ExplorerChanges, ExplorerTree, FlatTreeRow, read_explorer_directory};

use super::CresoWorkspace;

/// The visible rows and the status line under each expanded folder, rebuilt together whenever
/// the outline changes and shared with the Explorer view, which compares them by pointer.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct ExplorerListing {
    pub(crate) rows: Vec<FlatTreeRow>,
    /// Per row: why an expanded folder shows no children (a listing error, or still loading).
    pub(crate) statuses: Vec<Option<String>>,
    /// Why the project root could not be listed, if it could not.
    pub(crate) root_error: Option<String>,
}

impl ExplorerListing {
    fn new(rows: Vec<FlatTreeRow>, tree: &ExplorerTree) -> Self {
        let statuses = rows
            .iter()
            .map(|row| {
                if !row.is_expanded {
                    return None;
                }
                tree.listing_error(&row.path).map_or_else(
                    || (!tree.has_listing(&row.path)).then(|| tr!("common.loading").to_owned()),
                    |error| Some(error.to_string()),
                )
            })
            .collect();
        Self {
            rows,
            statuses,
            root_error: tree.listing_error(&tree.root_path).map(ToString::to_string),
        }
    }
}

#[derive(Default)]
pub(crate) struct ExplorerState {
    listing: Arc<ExplorerListing>,
    /// Visible directories whose children are needed.
    open_directories: Vec<PathBuf>,
    dirty: HashSet<PathBuf>,
    loading: HashSet<PathBuf>,
    task: Option<Task<()>>,
    reveal: Option<PathBuf>,
}

impl ExplorerState {
    pub(crate) fn rows(&self) -> &[FlatTreeRow] {
        &self.listing.rows
    }

    pub(crate) const fn listing(&self) -> &Arc<ExplorerListing> {
        &self.listing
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
        let Some(tree) = &mut self.explorer.tree else {
            return;
        };
        let respect_gitignore = self.config.explorer_respect_gitignore;
        let affected = |path: &Path| {
            changes.is_none_or(|changes| changes.affects_directory(path, respect_gitignore))
        };
        let open: HashSet<&Path> = self
            .explorer
            .visible_rows
            .open_directories
            .iter()
            .map(PathBuf::as_path)
            .collect();

        let removed = tree.retain_listings(|path| open.contains(path) || !affected(path));
        self.explorer.visible_rows.dirty.extend(
            open.into_iter()
                .chain(
                    self.explorer
                        .visible_rows
                        .loading
                        .iter()
                        .map(PathBuf::as_path),
                )
                .filter(|path| affected(path))
                .map(Path::to_path_buf),
        );
        if removed {
            self.update_explorer(cx);
        } else if !self.explorer.visible_rows.dirty.is_empty() {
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
        self.explorer.visible_rows.reveal = None;
        self.explorer.scroll.scroll_to_item(index, strategy);
    }

    /// Scrolls the column with the inline input so its row at `index` is visible. The column
    /// only builds the rows near the viewport, so the offset is computed from the row height.
    pub(super) fn scroll_explorer_to_prompt(&mut self, index: usize, window: &Window) {
        self.explorer.visible_rows.reveal = None;
        let mut scroll = self.explorer.scroll.0.borrow_mut();
        scroll.deferred_scroll_to_item = None;
        let offset = scroll.base_handle.offset();
        let top = crate::sidebar::reveal_scroll_top(
            -f32::from(offset.y),
            f32::from(scroll.base_handle.bounds().size.height),
            index,
            f32::from(crate::sidebar::tree_row_height(window)),
        );
        scroll.base_handle.set_offset(point(offset.x, px(-top)));
    }

    pub(super) fn reveal_explorer_path(&mut self, path: PathBuf, cx: &Context<'_, Self>) {
        self.explorer.visible_rows.reveal = Some(path);
        self.update_explorer(cx);
    }

    pub(super) fn retry_explorer_directory(&mut self, dir: &Path) {
        if self
            .explorer
            .tree
            .as_ref()
            .is_some_and(|tree| tree.listing_error(dir).is_some())
        {
            self.explorer.visible_rows.dirty.insert(dir.to_path_buf());
        }
    }

    pub(super) fn update_explorer(&mut self, cx: &Context<'_, Self>) {
        let Some(tree) = &self.explorer.tree else {
            return;
        };
        let outline = tree.visible_rows(&self.explorer.expanded_dirs);
        let rows = &mut self.explorer.visible_rows;
        let listing = ExplorerListing::new(outline.rows, tree);
        if *rows.listing != listing {
            rows.listing = Arc::new(listing);
        }
        rows.open_directories = outline.open_directories;
        self.load_explorer_directories(cx);
    }

    fn load_explorer_directories(&mut self, cx: &Context<'_, Self>) {
        let Some(tree) = &self.explorer.tree else {
            return;
        };
        let requested: Vec<_> = self
            .explorer
            .visible_rows
            .open_directories
            .iter()
            .filter(|dir| self.explorer.visible_rows.dirty.contains(*dir) || !tree.has_listing(dir))
            .cloned()
            .collect();

        if let Some(path) = &self.explorer.visible_rows.reveal {
            if let Some(index) = self.explorer.visible_rows.scroll_to_path(path) {
                self.reveal_explorer_row(index);
            } else if requested.is_empty() && self.explorer.visible_rows.loading.is_empty() {
                self.explorer.visible_rows.reveal = None;
            }
        }
        if requested.is_empty() || self.explorer.visible_rows.task.is_some() {
            return;
        }

        for dir in &requested {
            self.explorer.visible_rows.dirty.remove(dir);
        }
        self.explorer.visible_rows.loading = requested.iter().cloned().collect();
        let respect_gitignore = self.config.explorer_respect_gitignore;
        self.explorer.visible_rows.task = Some(cx.spawn(async move |this, cx| {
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
                ws.explorer.visible_rows.task.take();
                ws.explorer.visible_rows.loading.clear();
                if let Some(tree) = &mut ws.explorer.tree {
                    for (dir, listing) in listings {
                        if !ws.explorer.visible_rows.dirty.contains(&dir) {
                            tree.set_listing(dir, listing);
                        }
                    }
                }
                if ws.explorer.visible_rows.reveal.is_some() {
                    cx.notify();
                }
                ws.redraw_if_files_changed(cx, |ws, cx| ws.update_explorer(cx));
            });
        }));
    }

    /// Runs `update`, and draws the workspace again only if other files are listed afterwards.
    pub(super) fn redraw_if_files_changed(
        &mut self,
        cx: &mut Context<'_, Self>,
        update: impl FnOnce(&mut Self, &mut Context<'_, Self>),
    ) {
        let shown = Arc::clone(self.explorer.visible_rows.listing());
        update(self, cx);
        if !Arc::ptr_eq(&shown, self.explorer.visible_rows.listing()) {
            cx.notify();
        }
    }
}
