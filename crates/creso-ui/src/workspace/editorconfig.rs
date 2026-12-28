//! `.editorconfig` support: per-file indentation and save-time rules.
//!
//! Properties are resolved once per opened file on the background executor through a shared
//! per-directory cache and re-resolved only when the watcher reports a changed `.editorconfig`.
//! Nothing here runs while typing, scrolling, or rendering. The workspace glue lives in
//! `config.rs` (indentation, resolution) and `documents/save.rs` (save rules).

use std::collections::HashMap;
use std::path::Path;

use creso_core::{AppConfig, DocumentId, LineEnding};
use creso_kit::component::input::TabSize;
use creso_projects::ChangedPaths;
use creso_projects::editorconfig::{
    EditorConfigCache, EditorConfigProperties, IndentStyle, Indentation, SaveTransforms,
    is_editorconfig_path,
};

/// Resolved `.editorconfig` properties of the open documents and the shared file cache.
///
/// Every query takes the `editorconfig` setting so a disabled feature reads as "no properties".
#[derive(Default)]
pub(crate) struct EditorConfigState {
    cache: EditorConfigCache,
    resolved: HashMap<DocumentId, EditorConfigProperties>,
    /// Indentation last pushed to each editor, so unchanged results skip the editor notify.
    applied: HashMap<DocumentId, Indentation>,
    /// Bumped whenever cached files are invalidated; older resolutions are dropped.
    generation: u64,
    /// Documents whose explicit-save transforms are computing, with the pending `close_after`.
    transforming: HashMap<DocumentId, bool>,
}

/// A background resolution started by [`EditorConfigState::begin_resolve`].
pub(crate) struct ResolveTicket {
    pub(crate) cache: EditorConfigCache,
    pub(crate) generation: u64,
}

impl EditorConfigState {
    fn properties(&self, enabled: bool, doc_id: DocumentId) -> Option<&EditorConfigProperties> {
        enabled.then(|| self.resolved.get(&doc_id)).flatten()
    }

    /// Tab settings for the editor of `doc_id`.
    pub(crate) fn tab_size(&self, doc_id: DocumentId, config: &AppConfig) -> TabSize {
        to_tab_size(effective_indentation(
            self.properties(config.editorconfig, doc_id),
            config.tab_size,
            config.indent_with_tabs,
        ))
    }

    /// Records `tab` as applied to the editor of `doc_id`; returns `false` if it already was.
    pub(crate) fn mark_applied(&mut self, doc_id: DocumentId, tab: TabSize) -> bool {
        let indent = Indentation {
            size: tab.tab_size,
            hard_tabs: tab.hard_tabs,
        };
        self.applied.insert(doc_id, indent) != Some(indent)
    }

    /// Drops state of closed documents.
    pub(crate) fn retain_open(&mut self, is_open: impl Fn(&DocumentId) -> bool) {
        self.resolved.retain(|id, _| is_open(id));
        self.applied.retain(|id, _| is_open(id));
        self.transforming.retain(|id, _| is_open(id));
    }

    /// Forgets the properties of `doc_id` (it has no file on disk).
    pub(crate) fn forget(&mut self, doc_id: DocumentId) {
        self.resolved.remove(&doc_id);
    }

    pub(crate) fn begin_resolve(&self) -> ResolveTicket {
        ResolveTicket {
            cache: self.cache.clone(),
            generation: self.generation,
        }
    }

    /// Stores a finished resolution unless files were invalidated meanwhile.
    pub(crate) fn finish_resolve(
        &mut self,
        doc_id: DocumentId,
        generation: u64,
        props: EditorConfigProperties,
    ) -> bool {
        if generation != self.generation {
            return false;
        }
        if props.is_empty() {
            self.resolved.remove(&doc_id);
        } else {
            self.resolved.insert(doc_id, props);
        }
        true
    }

    /// Drops cached files touched by a watcher batch. Returns `true` when open documents must
    /// be resolved again.
    pub(crate) fn invalidate(&mut self, changed: &ChangedPaths) -> bool {
        match invalidated_dirs(changed) {
            None => self.cache.clear(),
            Some(dirs) if dirs.is_empty() => return false,
            Some(dirs) => {
                for dir in dirs {
                    self.cache.invalidate_dir(dir);
                }
            }
        }
        self.generation = self.generation.wrapping_add(1);
        true
    }

    /// Forgets every cached file, e.g. when the project (and so the watched tree) changes.
    /// Files outside the watched tree are re-read the next time a document resolves.
    /// Resolutions already running keep their result (tabs restored by the switch).
    pub(crate) fn forget_files(&self) {
        self.cache.clear();
    }

    /// Follows the `editorconfig` setting: turning it off drops every resolved property.
    pub(crate) fn set_enabled(&mut self, enabled: bool) {
        self.generation = self.generation.wrapping_add(1);
        if !enabled {
            self.resolved.clear();
            self.cache.clear();
        }
    }

    /// `end_of_line` of `doc_id`.
    pub(crate) fn line_ending(&self, enabled: bool, doc_id: DocumentId) -> Option<LineEnding> {
        self.properties(enabled, doc_id)?.end_of_line
    }

    /// Save transforms for an explicit save of `doc_id`, or `None` when there is nothing to do.
    pub(crate) fn save_transforms(
        &self,
        enabled: bool,
        doc_id: DocumentId,
    ) -> Option<SaveTransforms> {
        self.properties(enabled, doc_id)?.save_transforms()
    }

    /// Adds a save request to the transform running for `doc_id`. Returns `false` when none runs.
    pub(crate) fn join_transform(&mut self, doc_id: DocumentId, close_after: bool) -> bool {
        self.transforming
            .get_mut(&doc_id)
            .map(|close| *close |= close_after)
            .is_some()
    }

    pub(crate) fn begin_transform(&mut self, doc_id: DocumentId, close_after: bool) {
        self.transforming.insert(doc_id, close_after);
    }

    /// Ends the transform of `doc_id`; returns whether any joined request asked to close.
    pub(crate) fn finish_transform(&mut self, doc_id: DocumentId) -> bool {
        self.transforming.remove(&doc_id).unwrap_or(false)
    }
}

/// Apply a default tab style before resolving widths so `tab_width` wins for hard tabs.
pub(crate) fn effective_indentation(
    resolved: Option<&EditorConfigProperties>,
    global_tab_size: usize,
    indent_with_tabs: bool,
) -> Indentation {
    let global = global_tab_size.clamp(1, 16);
    let mut props = resolved.cloned().unwrap_or_default();
    if indent_with_tabs {
        props.indent_style.get_or_insert(IndentStyle::Tab);
    }
    props.indentation(global).map_or(
        Indentation {
            size: global,
            hard_tabs: indent_with_tabs,
        },
        |indent| Indentation {
            size: indent.size.clamp(1, 16),
            hard_tabs: indent.hard_tabs,
        },
    )
}

/// Directories whose cached `.editorconfig` must be dropped for a watcher batch:
/// `None` means everything (the watcher lost track and needs a rescan).
pub(crate) fn invalidated_dirs(changed: &ChangedPaths) -> Option<Vec<&Path>> {
    if changed.needs_rescan() {
        return None;
    }
    Some(
        changed
            .paths()
            .iter()
            .filter(|path| is_editorconfig_path(path))
            .filter_map(|path| path.parent())
            .collect(),
    )
}

const fn to_tab_size(indent: Indentation) -> TabSize {
    TabSize {
        tab_size: indent.size,
        hard_tabs: indent.hard_tabs,
    }
}

#[cfg(test)]
mod tests;
