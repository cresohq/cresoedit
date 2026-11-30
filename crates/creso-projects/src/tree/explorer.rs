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
        entries.push(ExplorerEntry {
            name: entry.file_name().to_string_lossy().into_owned(),
            is_dir: entry.file_type().is_some_and(|kind| kind.is_dir()),
            path: entry.into_path(),
        });
    }
    entries.sort_by_cached_key(|entry| {
        (
            !entry.is_dir,
            entry.name.to_ascii_lowercase(),
            entry.name.clone(),
        )
    });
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
mod tests {
    use std::collections::HashSet;
    use std::error::Error;
    use std::fs;
    use std::path::{Path, PathBuf};

    use tempfile::tempdir;

    use super::{ExplorerTree, read_explorer_directory};
    use crate::{DEFAULT_MAX_INDEX_ENTRIES, scan_project_files};

    #[test]
    fn explorer_loads_each_folder_without_a_project_wide_limit() -> Result<(), Box<dyn Error>> {
        let temp = tempdir()?;
        let root = temp.path().canonicalize()?;
        let big = root.join("generated");
        let source = root.join("source");
        fs::create_dir(&big)?;
        fs::create_dir(&source)?;
        let main = source.join("main.rs");
        fs::write(&main, "")?;
        fs::write(root.join(".gitignore"), "generated/\n")?;
        for n in 0..=DEFAULT_MAX_INDEX_ENTRIES {
            fs::write(big.join(format!("{n:05}.txt")), "")?;
        }

        let mut tree = ExplorerTree::new(root.clone(), read_explorer_directory(&root, false)?);
        let collapsed = tree.visible_rows(&HashSet::new());
        assert_eq!(collapsed.open_directories, std::slice::from_ref(&root));
        assert_eq!(collapsed.rows.len(), 3);
        assert_eq!(
            scan_project_files(&root, DEFAULT_MAX_INDEX_ENTRIES, false).len(),
            DEFAULT_MAX_INDEX_ENTRIES
        );

        let expanded = HashSet::from([big.clone(), source.clone()]);
        assert_eq!(
            tree.visible_rows(&expanded).open_directories,
            [root, big.clone(), source.clone()]
        );
        let large_listing = read_explorer_directory(&big, false)?;
        assert_eq!(large_listing.len(), DEFAULT_MAX_INDEX_ENTRIES + 1);
        tree.set_listing(big.clone(), Ok(large_listing));
        tree.set_listing(source.clone(), read_explorer_directory(&source, false));
        let rows = tree.visible_rows(&expanded).rows;
        assert!(rows.iter().any(|row| row.path == main));
        assert_eq!(
            rows.iter().filter(|row| row.path.starts_with(&big)).count(),
            DEFAULT_MAX_INDEX_ENTRIES + 2
        );
        Ok(())
    }

    #[test]
    fn listing_hides_atomic_save_temp_siblings() -> Result<(), Box<dyn Error>> {
        let temp = tempdir()?;
        let root = temp.path().canonicalize()?;
        fs::write(root.join("main.rs"), "fn main() {}\n")?;
        fs::write(root.join(".main.rs.creso-tmp-999-123456"), "tmp\n")?;

        let names: Vec<_> = read_explorer_directory(&root, false)?
            .into_iter()
            .map(|entry| entry.name)
            .collect();
        assert_eq!(names, ["main.rs"]);
        Ok(())
    }

    #[test]
    fn listing_inherits_ignore_rules_and_has_no_builtin_folder_exclusions()
    -> Result<(), Box<dyn Error>> {
        let temp = tempdir()?;
        let root = temp.path().canonicalize()?;
        let packages = root.join("packages");
        fs::create_dir_all(packages.join("build"))?;
        fs::create_dir_all(packages.join("node_modules"))?;
        fs::create_dir_all(root.join(".git/info"))?;
        fs::write(
            root.join(".gitignore"),
            "/packages/*.tmp\npackages/build/\n",
        )?;
        fs::write(root.join(".git/info/exclude"), "excluded.txt\n")?;
        fs::write(packages.join(".ignore"), "*.log\n")?;
        for name in ["notes.tmp", "notes.log", "excluded.txt", "a.rs"] {
            fs::write(packages.join(name), "")?;
        }

        let names = |dir: &Path, respect| {
            read_explorer_directory(dir, respect).map(|entries| {
                entries
                    .into_iter()
                    .map(|entry| entry.name)
                    .collect::<Vec<_>>()
            })
        };
        assert_eq!(names(&packages, true)?, ["node_modules", ".ignore", "a.rs"]);
        assert_eq!(
            names(&packages, false)?,
            [
                "build",
                "node_modules",
                ".ignore",
                "a.rs",
                "excluded.txt",
                "notes.log",
                "notes.tmp"
            ]
        );
        assert!(names(&root, false)?.iter().any(|name| name == ".git"));
        Ok(())
    }

    #[test]
    fn restores_a_legacy_compact_folder_session() -> Result<(), Box<dyn Error>> {
        let temp = tempdir()?;
        let root = temp.path().canonicalize()?;
        let parent = root.join("parent");
        let leaf = parent.join("leaf");
        let file = leaf.join("main.rs");
        fs::create_dir_all(&leaf)?;
        fs::write(&file, "")?;
        let mut tree = ExplorerTree::new(root.clone(), read_explorer_directory(&root, true)?);
        let expanded = HashSet::from([leaf.clone()]);

        assert_eq!(
            tree.visible_rows(&expanded).open_directories,
            [root, parent.clone()]
        );
        tree.set_listing(parent.clone(), read_explorer_directory(&parent, true));
        assert!(
            tree.visible_rows(&expanded)
                .open_directories
                .contains(&leaf)
        );
        tree.set_listing(leaf.clone(), read_explorer_directory(&leaf, true));
        let rows = tree.visible_rows(&expanded).rows;
        assert_eq!(
            rows.iter()
                .map(|row| row.path.clone())
                .collect::<Vec<PathBuf>>(),
            [leaf, file]
        );
        assert_eq!(
            rows.first().map(|row| row.name.as_str()),
            Some("parent/leaf")
        );
        Ok(())
    }
}
