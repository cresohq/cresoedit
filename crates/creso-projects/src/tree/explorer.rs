//! On-demand directory listings and the file explorer's visible rows.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use creso_core::LanguageId;
use ignore::WalkBuilder;

use super::{CompactSegment, FlatTreeRow};
use crate::ProjectError;
use crate::skip::is_atomic_save_temp_name;

/// A cached directory listing. An error is distinct from a successfully listed empty directory.
pub type ExplorerListing = Result<Vec<ExplorerEntry>, ProjectError>;

/// A direct child of a listed directory.
#[derive(Debug)]
pub struct ExplorerEntry {
    path: PathBuf,
    name: String,
    is_dir: bool,
}

/// Reads only the direct children of `dir`. Ignore rules inherited from parent directories are
/// applied when enabled. Symlinked directories are shown as entries and are not traversed.
///
/// # Errors
///
/// Returns an error if the directory cannot be read.
pub fn read_explorer_directory(dir: &Path, respect_gitignore: bool) -> ExplorerListing {
    if creso_ssh::is_remote(dir) {
        return read_remote_directory(dir);
    }
    if !std::fs::symlink_metadata(dir)?.is_dir() {
        return Err(ProjectError::InvalidDirectory(dir.to_path_buf()));
    }
    let walker = WalkBuilder::new(dir)
        .hidden(false)
        .max_depth(Some(1))
        .follow_links(false)
        .require_git(false)
        .ignore(respect_gitignore)
        .git_ignore(respect_gitignore)
        .git_global(respect_gitignore)
        .git_exclude(respect_gitignore)
        .build();

    let mut entries = Vec::new();
    for entry in walker {
        let entry = entry?;
        if entry.depth() == 0 {
            if !entry.file_type().is_some_and(|kind| kind.is_dir()) {
                return Err(ProjectError::InvalidDirectory(dir.to_path_buf()));
            }
            continue;
        }
        if is_atomic_save_temp_name(entry.file_name()) {
            continue;
        }
        let is_dir = entry.file_type().is_some_and(|kind| kind.is_dir());
        #[cfg(target_os = "linux")]
        if is_dir
            && crate::sandbox_placeholders::is_protected_name(entry.file_name())
            && crate::sandbox_placeholders::hide_placeholder(entry.path())
        {
            continue;
        }
        entries.push(ExplorerEntry {
            name: entry.file_name().to_string_lossy().into_owned(),
            is_dir,
            path: entry.into_path(),
        });
    }
    sort_entries(&mut entries);
    Ok(entries)
}

/// Folders first, then case-insensitive by name.
fn sort_entries(entries: &mut [ExplorerEntry]) {
    entries.sort_by_cached_key(|entry| {
        (
            !entry.is_dir,
            entry.name.to_ascii_lowercase(),
            entry.name.clone(),
        )
    });
}

/// Lists a folder on an SSH host (all entries; `.gitignore` is not applied remotely).
fn read_remote_directory(dir: &Path) -> ExplorerListing {
    let mut entries: Vec<ExplorerEntry> = creso_ssh::ops::list_dir(dir)?
        .into_iter()
        .filter(|entry| !entry.name.contains(creso_core::ATOMIC_SAVE_TEMP_MARKER))
        .map(|entry| ExplorerEntry {
            path: dir.join(&entry.name),
            is_dir: entry.kind == creso_ssh::fs::EntryKind::Dir,
            name: entry.name,
        })
        .collect();
    sort_entries(&mut entries);
    Ok(entries)
}

/// Lists the root and expanded folders independently of the Quick Open index.
#[derive(Debug)]
pub struct ExplorerTree {
    /// Canonical project root.
    pub root_path: PathBuf,
    listings: HashMap<PathBuf, ExplorerListing>,
}

/// A snapshot of the expanded tree used for Explorer rendering and navigation.
#[derive(Debug, Default)]
pub struct ExplorerRows {
    /// File and directory rows in outline order.
    pub rows: Vec<FlatTreeRow>,
    /// Visible directories whose children are needed.
    pub open_directories: Vec<PathBuf>,
}

impl ExplorerTree {
    /// Creates a tree with a previously loaded project root.
    pub fn new(root_path: PathBuf, entries: Vec<ExplorerEntry>) -> Self {
        Self {
            listings: HashMap::from([(root_path.clone(), Ok(entries))]),
            root_path,
        }
    }

    /// Stores the result of one directory read.
    pub fn set_listing(&mut self, path: PathBuf, listing: ExplorerListing) {
        self.listings.insert(path, listing);
    }

    /// Returns whether a directory has a cached listing or error.
    pub fn has_listing(&self, path: &Path) -> bool {
        self.listings.contains_key(path)
    }

    /// Returns the error from the latest directory read, if it failed.
    pub fn listing_error(&self, path: &Path) -> Option<&ProjectError> {
        self.listings.get(path)?.as_ref().err()
    }

    /// Retains listings for the requested directories and reports whether any were removed.
    pub fn retain_listings(&mut self, mut keep: impl FnMut(&Path) -> bool) -> bool {
        let previous_count = self.listings.len();
        self.listings.retain(|path, _| keep(path));
        self.listings.len() != previous_count
    }

    /// Projects cached listings into display order and records which directories are open.
    pub fn visible_rows(&self, expanded: &HashSet<PathBuf>) -> ExplorerRows {
        // Older sessions can contain only the leaf of an expanded compact folder chain.
        let ancestors = expanded
            .iter()
            .flat_map(|path| {
                path.ancestors()
                    .skip(1)
                    .take_while(|parent| *parent != self.root_path)
            })
            .collect();
        let mut outline = ExplorerRows::default();
        self.append_children(&self.root_path, 0, expanded, &ancestors, &mut outline);
        outline
    }

    fn append_children(
        &self,
        directory: &Path,
        depth: usize,
        expanded: &HashSet<PathBuf>,
        ancestors: &HashSet<&Path>,
        outline: &mut ExplorerRows,
    ) {
        outline.open_directories.push(directory.to_path_buf());
        let Some(Ok(entries)) = self.listings.get(directory) else {
            return;
        };
        for entry in entries {
            let mut current = entry;
            let mut name = entry.name.clone();
            let mut is_expanded = expanded.contains(&entry.path);
            let mut segments = Vec::new();
            if entry.is_dir {
                loop {
                    segments.push(CompactSegment {
                        name: current.name.clone(),
                        path: current.path.clone(),
                    });
                    let listing = self.listings.get(&current.path);
                    if !is_expanded
                        && listing.is_none()
                        && ancestors.contains(current.path.as_path())
                    {
                        outline.open_directories.push(current.path.clone());
                    }
                    let Some(Ok(children)) = listing else {
                        break;
                    };
                    let [child] = children.as_slice() else {
                        break;
                    };
                    let child_expanded = expanded.contains(&child.path);
                    if !child.is_dir || (is_expanded && !child_expanded) {
                        break;
                    }
                    if is_expanded || ancestors.contains(current.path.as_path()) {
                        outline.open_directories.push(current.path.clone());
                    }
                    is_expanded |= child_expanded;
                    name.push('/');
                    name.push_str(&child.name);
                    current = child;
                }
            }
            outline.rows.push(FlatTreeRow {
                path: current.path.clone(),
                name,
                segments,
                depth,
                is_dir: entry.is_dir,
                is_expanded: entry.is_dir && is_expanded,
                language: if entry.is_dir {
                    LanguageId::PlainText
                } else {
                    LanguageId::from_path(&entry.path)
                },
            });
            if entry.is_dir && is_expanded {
                self.append_children(&current.path, depth + 1, expanded, ancestors, outline);
            }
        }
    }
}

#[cfg(test)]
mod tests;
