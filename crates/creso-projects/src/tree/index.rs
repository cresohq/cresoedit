use std::collections::HashMap;
use std::path::{Path, PathBuf};

use creso_core::LanguageId;
use ignore::WalkBuilder;

use super::TreeNode;
use crate::ProjectError;
use crate::skip::is_always_skipped_entry_name;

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
    let mut truncated = false;
    let walker = WalkBuilder::new(root)
        .hidden(false)
        .require_git(false)
        .git_ignore(respect_gitignore)
        .git_global(respect_gitignore)
        .git_exclude(respect_gitignore)
        .filter_entry(|entry| !is_always_skipped_entry_name(entry.file_name()))
        .build();

    for entry in walker.flatten().filter(|entry| entry.depth() != 0) {
        let is_dir = entry
            .file_type()
            .is_some_and(|file_type| file_type.is_dir());
        if !is_dir && files.len() >= max_entries {
            truncated = true;
            break;
        }

        let entry_path = entry.into_path();
        visit(&entry_path, is_dir);
        if !is_dir {
            let relative_path = entry_path
                .strip_prefix(root)
                .unwrap_or(&entry_path)
                .to_string_lossy()
                .replace('\\', "/");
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
mod tests {
    use std::collections::HashSet;
    use std::error::Error;
    use std::fs;
    use std::time::Instant;

    use tempfile::tempdir;

    use super::{DEFAULT_MAX_INDEX_ENTRIES, scan_project_tree};
    use crate::tree::flatten_visible_rows;

    #[test]
    fn scans_directories_first_and_respects_gitignore() -> Result<(), Box<dyn Error>> {
        let temp = tempdir()?;
        let root = temp.path();

        // Initialize a fake .git directory so `ignore` honors .gitignore files.
        fs::create_dir_all(root.join(".git"))?;
        fs::write(root.join(".gitignore"), "ignored_dir/\n*.log\n")?;
        fs::create_dir_all(root.join("ignored_dir"))?;
        fs::write(root.join("ignored_dir/secret.rs"), "")?;
        fs::write(root.join("debug.log"), "")?;

        fs::create_dir_all(root.join("src"))?;
        fs::write(root.join("src/main.rs"), "fn main() {}\n")?;
        fs::write(root.join("Cargo.toml"), "[package]\n")?;

        let index = scan_project_tree(root, DEFAULT_MAX_INDEX_ENTRIES, true)?;
        let rel_paths: Vec<&str> = index
            .files
            .iter()
            .map(|f| f.relative_path.as_str())
            .collect();

        assert!(rel_paths.contains(&"src/main.rs"));
        assert!(rel_paths.contains(&"Cargo.toml"));
        assert!(!rel_paths.contains(&"debug.log"));
        assert!(!rel_paths.contains(&"ignored_dir/secret.rs"));

        // Directories must sort ahead of files.
        let first_child = index.root.children.first().ok_or("expected child")?;
        assert!(first_child.is_dir);
        assert_eq!(first_child.name, "src");

        // Flattening collapsed vs expanded.
        let mut expanded = HashSet::new();
        let collapsed = flatten_visible_rows(&index.root, &expanded);
        assert!(!collapsed.iter().any(|row| row.name == "main.rs"));

        expanded.insert(first_child.path.clone());
        let open = flatten_visible_rows(&index.root, &expanded);
        assert!(
            open.iter()
                .any(|row| row.name == "main.rs" && row.depth == 1)
        );
        Ok(())
    }

    #[test]
    fn scan_skips_internal_autosave_temp_files() -> Result<(), Box<dyn Error>> {
        let temp = tempdir()?;
        let root = temp.path();
        fs::write(root.join("main.rs"), "fn main() {}\n")?;
        fs::write(root.join(".main.rs.creso-tmp-999-123456"), "tmp\n")?;

        let index = scan_project_tree(root, DEFAULT_MAX_INDEX_ENTRIES, true)?;
        let names: Vec<&str> = index
            .root
            .children
            .iter()
            .map(|c| c.name.as_str())
            .collect();
        assert_eq!(names, ["main.rs"]);
        Ok(())
    }

    #[test]
    fn scan_can_include_gitignored_entries_when_requested() -> Result<(), Box<dyn Error>> {
        let temp = tempdir()?;
        let root = temp.path();
        fs::create_dir_all(root.join(".git"))?;
        fs::write(root.join(".gitignore"), "ignored/\n")?;
        fs::create_dir_all(root.join("ignored"))?;
        fs::write(
            root.join("ignored/visible_when_unignored.rs"),
            "fn x() {}\n",
        )?;

        let respected = scan_project_tree(root, DEFAULT_MAX_INDEX_ENTRIES, true)?;
        let ignored = scan_project_tree(root, DEFAULT_MAX_INDEX_ENTRIES, false)?;

        assert!(
            !respected
                .files
                .iter()
                .map(|f| f.relative_path.as_str())
                .any(|path| path == "ignored/visible_when_unignored.rs")
        );
        assert!(
            ignored
                .files
                .iter()
                .map(|f| f.relative_path.as_str())
                .any(|path| path == "ignored/visible_when_unignored.rs")
        );
        Ok(())
    }

    #[test]
    fn scan_still_skips_heavy_dirs_when_gitignore_disabled() -> Result<(), Box<dyn Error>> {
        let temp = tempdir()?;
        let root = temp.path();
        fs::create_dir_all(root.join(".git"))?;
        fs::write(root.join(".gitignore"), "target/\nsecret/\n")?;
        fs::create_dir_all(root.join("target/debug"))?;
        fs::write(root.join("target/debug/blob.o"), "")?;
        fs::create_dir_all(root.join("node_modules/pkg"))?;
        fs::write(root.join("node_modules/pkg/index.js"), "")?;
        fs::create_dir_all(root.join("secret"))?;
        fs::write(root.join("secret/token.env"), "TOKEN=1\n")?;
        fs::write(root.join("src.rs"), "")?;

        let index = scan_project_tree(root, DEFAULT_MAX_INDEX_ENTRIES, false)?;
        let rel_paths: Vec<&str> = index
            .files
            .iter()
            .map(|f| f.relative_path.as_str())
            .collect();

        assert!(rel_paths.contains(&"src.rs"));
        assert!(rel_paths.contains(&"secret/token.env"));
        assert!(!rel_paths.iter().any(|path| path.starts_with("target/")));
        assert!(
            !rel_paths
                .iter()
                .any(|path| path.starts_with("node_modules/"))
        );
        assert!(
            !index
                .root
                .children
                .iter()
                .any(|node| node.name == "target" || node.name == "node_modules")
        );
        Ok(())
    }

    #[test]
    fn scan_caps_files_and_stops_walking() -> Result<(), Box<dyn Error>> {
        let temp = tempdir()?;
        let root = temp.path();
        fs::create_dir_all(root.join("many"))?;
        for index in 0..400 {
            fs::write(root.join("many").join(format!("f{index:03}.rs")), "")?;
        }

        let started = Instant::now();
        let index = scan_project_tree(root, 50, false)?;
        let elapsed = started.elapsed();

        assert!(index.truncated);
        assert_eq!(index.files.len(), 50);
        // Cap must abort the walk; a full 400-file scan of this tiny tree is well under 50ms,
        // so a generous budget still guards against regressions that keep walking forever.
        assert!(
            elapsed.as_millis() < 2_000,
            "capped scan took too long: {elapsed:?}"
        );
        Ok(())
    }

    #[test]
    fn scan_caps_files_but_keeps_directory_structure() -> Result<(), Box<dyn Error>> {
        let temp = tempdir()?;
        let root = temp.path();
        fs::create_dir_all(root.join("a/deep"))?;
        fs::create_dir_all(root.join("z"))?;
        fs::write(root.join("a/deep/first.rs"), "")?;
        fs::write(root.join("z/second.rs"), "")?;

        let index = scan_project_tree(root, 1, false)?;
        assert!(index.truncated);
        let [file] = index.files.as_slice() else {
            return Err("expected one indexed file".into());
        };
        assert!(matches!(
            file.relative_path.as_str(),
            "a/deep/first.rs" | "z/second.rs"
        ));
        // Early walk stop may leave later sibling dirs undiscovered once the file cap hits.
        assert!(
            index
                .root
                .children
                .iter()
                .any(|node| { matches!(node.name.as_str(), "a" | "z") && node.is_dir })
        );
        assert!(!scan_project_tree(root, 2, false)?.truncated);
        Ok(())
    }
}
