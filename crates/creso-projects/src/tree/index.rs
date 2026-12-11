use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;

use creso_core::LanguageId;
use ignore::WalkBuilder;
use tracing::debug;

use super::TreeNode;
use crate::ProjectError;
use crate::skip::{is_always_skipped_entry_name, path_has_always_skipped_component};

/// Default upper bound on indexed files to keep huge monorepos snappy.
pub const DEFAULT_MAX_INDEX_ENTRIES: usize = 25_000;

/// Indexed file entry used by Quick Open fuzzy search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectFile {
    /// Absolute path on disk.
    pub full_path: PathBuf,
    /// Forward-slash normalized relative path from the project root.
    pub relative_path: String,
    /// Detected language for badges/icons.
    pub language: LanguageId,
}

/// Complete scan snapshot of a project directory.
#[derive(Debug, Clone)]
pub struct ProjectIndex {
    /// Canonical project root directory.
    pub root_path: PathBuf,
    /// Hierarchical tree rooted at `root_path`.
    pub root: TreeNode,
    /// Flat list of indexed files for Quick Open.
    pub files: Vec<ProjectFile>,
    /// `true` if file indexing hit the configured cap and additional files were skipped.
    pub truncated: bool,
}

/// Scans `root` and optionally respects `.gitignore` (while keeping dotfiles visible except
/// always-skipped noise such as `.git/` and heavy build roots like `target/`).
///
/// Git-tracked files are always seeded into the flat file list (Cursor/VS Code Quick Open
/// parity), even when their path matches a `.gitignore` rule. The entry cap prefers those
/// tracked files so huge ignored trees cannot crowd them out.
///
/// # Errors
///
/// Returns [`ProjectError::InvalidDirectory`] if `root` is not an existing directory.
pub fn scan_project_tree(
    root: &Path,
    max_entries: usize,
    respect_gitignore: bool,
) -> Result<ProjectIndex, ProjectError> {
    if !root.is_dir() {
        return Err(ProjectError::InvalidDirectory(root.to_path_buf()));
    }

    let canonical_root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let mut children_map: HashMap<PathBuf, Vec<(PathBuf, bool)>> = HashMap::new();
    let (files, truncated) = collect_project_files(
        &canonical_root,
        max_entries,
        respect_gitignore,
        |path, is_dir| {
            if let Some(parent) = path.parent() {
                children_map
                    .entry(parent.to_path_buf())
                    .or_default()
                    .push((path.to_path_buf(), is_dir));
            }
        },
    );
    let root_node = build_tree_node(&canonical_root, true, &children_map);

    Ok(ProjectIndex {
        root_path: canonical_root,
        root: root_node,
        files,
        truncated,
    })
}

/// Collects the bounded flat file list for Quick Open without building a directory tree.
///
/// See [`scan_project_tree`] for gitignore / tracked-file semantics.
pub fn scan_project_files(
    root: &Path,
    max_entries: usize,
    respect_gitignore: bool,
) -> Vec<ProjectFile> {
    collect_project_files(root, max_entries, respect_gitignore, |_, _| {}).0
}

fn collect_project_files(
    root: &Path,
    max_entries: usize,
    respect_gitignore: bool,
    mut visit: impl FnMut(&Path, bool),
) -> (Vec<ProjectFile>, bool) {
    let mut files = Vec::new();
    let mut seen_relative = HashSet::new();
    let mut visited_paths = HashSet::new();
    let mut truncated = false;

    for relative_path in git_tracked_relative_paths(root) {
        if path_has_always_skipped_component(Path::new(&relative_path)) {
            continue;
        }
        let full_path = root.join(&relative_path);
        if !full_path.is_file() {
            continue;
        }
        if files.len() >= max_entries {
            truncated = true;
            break;
        }
        visit_file_with_ancestors(root, &full_path, &mut visited_paths, &mut visit);
        seen_relative.insert(relative_path.clone());
        files.push(ProjectFile {
            language: LanguageId::from_path(&full_path),
            full_path,
            relative_path,
        });
    }

    if !truncated {
        let walker = WalkBuilder::new(root)
            .hidden(false)
            .require_git(false)
            .ignore(respect_gitignore)
            .git_ignore(respect_gitignore)
            .git_global(respect_gitignore)
            .git_exclude(respect_gitignore)
            .filter_entry(|entry| !is_always_skipped_entry_name(entry.file_name()))
            .build();

        for entry in walker.flatten().filter(|entry| entry.depth() != 0) {
            let is_dir = entry
                .file_type()
                .is_some_and(|file_type| file_type.is_dir());
            let entry_path = entry.into_path();
            if is_dir {
                if visited_paths.insert(entry_path.clone()) {
                    visit(&entry_path, true);
                }
                continue;
            }

            let relative_path = entry_path
                .strip_prefix(root)
                .unwrap_or(&entry_path)
                .to_string_lossy()
                .replace('\\', "/");
            if seen_relative.contains(&relative_path) {
                if visited_paths.insert(entry_path.clone()) {
                    visit(&entry_path, false);
                }
                continue;
            }
            if files.len() >= max_entries {
                truncated = true;
                break;
            }
            if visited_paths.insert(entry_path.clone()) {
                visit(&entry_path, false);
            }
            seen_relative.insert(relative_path.clone());
            files.push(ProjectFile {
                language: LanguageId::from_path(&entry_path),
                full_path: entry_path,
                relative_path,
            });
        }
    }

    files.sort_by_cached_key(|file| file.relative_path.to_ascii_lowercase());
    (files, truncated)
}

/// Lists forward-slash relative paths from `git ls-files -z`, or an empty list when Git is
/// unavailable / the directory is not a repository.
fn git_tracked_relative_paths(root: &Path) -> Vec<String> {
    let mut command = Command::new("git");
    creso_core::child_env::sanitize(&mut command);
    creso_core::search_path::apply(&mut command);
    let output = match command
        .arg("-C")
        .arg(root)
        .args(["ls-files", "-z"])
        .output()
    {
        Ok(output) => output,
        Err(err) => {
            debug!(path = %root.display(), ?err, "git ls-files unavailable for Quick Open seed");
            return Vec::new();
        }
    };
    if !output.status.success() {
        return Vec::new();
    }

    output
        .stdout
        .split(|byte| *byte == 0)
        .filter(|chunk| !chunk.is_empty())
        .map(|chunk| String::from_utf8_lossy(chunk).replace('\\', "/"))
        .collect()
}

fn visit_file_with_ancestors(
    root: &Path,
    file: &Path,
    visited_paths: &mut HashSet<PathBuf>,
    visit: &mut impl FnMut(&Path, bool),
) {
    let Ok(relative) = file.strip_prefix(root) else {
        if visited_paths.insert(file.to_path_buf()) {
            visit(file, false);
        }
        return;
    };
    let mut current = root.to_path_buf();
    let components = relative.components().collect::<Vec<_>>();
    for (index, component) in components.iter().enumerate() {
        current.push(component);
        let is_last = index + 1 == components.len();
        if visited_paths.insert(current.clone()) {
            visit(&current, !is_last);
        }
    }
}

fn build_tree_node(
    path: &Path,
    is_dir: bool,
    children_map: &HashMap<PathBuf, Vec<(PathBuf, bool)>>,
) -> TreeNode {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .map_or_else(|| path.display().to_string(), ToOwned::to_owned);

    let mut children = if is_dir {
        children_map.get(path).map_or_default(|entries| {
            entries
                .iter()
                .map(|(child_path, child_is_dir)| {
                    build_tree_node(child_path, *child_is_dir, children_map)
                })
                .collect::<Vec<_>>()
        })
    } else {
        Vec::new()
    };

    children.sort_by(|left, right| {
        right.is_dir.cmp(&left.is_dir).then_with(|| {
            left.name
                .to_ascii_lowercase()
                .cmp(&right.name.to_ascii_lowercase())
        })
    });

    TreeNode {
        path: path.to_path_buf(),
        name,
        is_dir,
        children,
    }
}

#[cfg(test)]
mod tests;
