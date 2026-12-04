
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
fn listing_inherits_ignore_rules_and_has_no_builtin_folder_exclusions() -> Result<(), Box<dyn Error>>
{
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
