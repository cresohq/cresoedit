use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;

use creso_core::LanguageId;
use ignore::WalkBuilder;
use tracing::debug;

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

/// Collects the bounded flat file list for Quick Open.
///
/// Respects `.gitignore` / `.ignore` when `respect_gitignore` is set, while keeping dotfiles
/// visible except always-skipped noise such as `.git/` and heavy build roots like `target/`.
///
/// Git-tracked files are always seeded into the list (Cursor/VS Code Quick Open parity), even
/// when their path matches a `.gitignore` rule. The entry cap prefers those tracked files so huge
/// ignored trees cannot crowd them out.
pub fn scan_project_files(
    root: &Path,
    max_entries: usize,
    respect_gitignore: bool,
) -> Vec<ProjectFile> {
    if creso_ssh::is_remote(root) {
        return scan_remote_project_files(root, max_entries, respect_gitignore);
    }
    let mut files = Vec::new();
    let mut seen_relative = HashSet::new();

    for relative_path in git_tracked_relative_paths(root) {
        if path_has_always_skipped_component(Path::new(&relative_path)) {
            continue;
        }
        let full_path = root.join(&relative_path);
        if !full_path.is_file() {
            continue;
        }
        if files.len() >= max_entries {
            return sorted(files);
        }
        seen_relative.insert(relative_path.clone());
        files.push(ProjectFile {
            language: LanguageId::from_path(&full_path),
            full_path,
            relative_path,
        });
    }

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
        if entry
            .file_type()
            .is_some_and(|file_type| file_type.is_dir())
        {
            continue;
        }
        let entry_path = entry.into_path();
        let relative_path = entry_path
            .strip_prefix(root)
            .unwrap_or(&entry_path)
            .to_string_lossy()
            .replace('\\', "/");
        if seen_relative.contains(&relative_path) {
            continue;
        }
        if files.len() >= max_entries {
            break;
        }
        seen_relative.insert(relative_path.clone());
        files.push(ProjectFile {
            language: LanguageId::from_path(&entry_path),
            full_path: entry_path,
            relative_path,
        });
    }

    sorted(files)
}

/// Whether `files` (from [`scan_project_files`]) lists every one of `changed`, paths relative to
/// the project root.
///
/// Most programs save a file by replacing it, which looks like a new file to the watcher. When
/// all changed files are listed and still exist, the list is up to date.
pub fn lists_all_files<'a>(
    files: &[ProjectFile],
    changed: impl IntoIterator<Item = &'a PathBuf>,
) -> bool {
    changed.into_iter().all(|path| {
        path.to_str().is_some_and(|path| {
            let path = path.replace('\\', "/");
            files.iter().any(|file| file.relative_path == path)
        })
    })
}

/// Lists the files of a project on an SSH host (`git ls-files` there, or `find`).
fn scan_remote_project_files(
    root: &Path,
    max_entries: usize,
    respect_gitignore: bool,
) -> Vec<ProjectFile> {
    let listed = match creso_ssh::ops::list_files(root, max_entries, respect_gitignore) {
        Ok(listed) => listed,
        Err(err) => {
            debug!(path = %root.display(), %err, "Remote Quick Open listing failed");
            return Vec::new();
        }
    };
    let files = listed
        .into_iter()
        .filter_map(|full_path| {
            let relative_path = full_path
                .strip_prefix(root)
                .ok()?
                .to_string_lossy()
                .into_owned();
            (!path_has_always_skipped_component(Path::new(&relative_path))).then(|| ProjectFile {
                language: LanguageId::from_path(&full_path),
                full_path,
                relative_path,
            })
        })
        .collect();
    sorted(files)
}

fn sorted(mut files: Vec<ProjectFile>) -> Vec<ProjectFile> {
    files.sort_by_cached_key(|file| file.relative_path.to_ascii_lowercase());
    files
}

/// Lists forward-slash relative paths from `git ls-files -z`, or an empty list when Git is
/// unavailable / the directory is not a repository.
fn git_tracked_relative_paths(root: &Path) -> Vec<String> {
    let mut command = Command::new("git");
    creso_core::child_env::sanitize(&mut command);
    creso_core::child_env::hide_console(&mut command);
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

#[cfg(test)]
mod tests;
